//! Tela "Consumo" (Fase 6) e notificações (Fase 7).
//!
//! ## Segundo plano
//! - A thread `duo-metrics` tem **conexão SQLite própria** (o índice inicial leva alguns
//!   segundos e não pode travar o `Store` da sidebar). Ela indexa os `.jsonl` de forma
//!   incremental (`indexer::index_account`) e grava snapshots dos limites lidos do
//!   `.claude.json` de cada conta. Os pedidos chegam por canal e são agrupados (debounce de
//!   1,5 s, no máximo 5 s).
//! - Gatilhos: início do app, `sessions-changed` (watcher de `projects/`), mudança no
//!   `.claude.json` de alguma conta (watcher deste módulo), `config-changed` e `metrics_reindex`.
//! - Ao terminar uma indexação: `metrics-updated` `{accounts, events, duration_ms}`.
//!   Ao gravar limites: `limits-updated` `{account}` (um por conta).
//!
//! ## Ao vivo
//! - `rate-limit` `{account, raw}` (emitido pelo chat a cada `rate_limit_event` do CLI): vira
//!   `Limits` (utilization × 100, `resetsAt` em RFC 3339), gera snapshot e alertas e emite
//!   `limits-updated`.
//! - `chat-attention` `{tab_id, account, kind: "done"|"permission", title}`: notificação do
//!   Windows, só se a janela do app não estiver focada.
//! - Clique numa notificação: foca a janela e emite `notification-clicked` com o `extra`
//!   da notificação (`{kind, account, tab_id?}`).
//!
//! ## Comandos
//! `metrics_report`, `metrics_limits`, `metrics_limit_history`, `metrics_compare`,
//! `metrics_facets`, `metrics_export`, `metrics_get_prefs`, `metrics_set_prefs`,
//! `metrics_set_thresholds`, `metrics_reindex`, `metrics_status`, `metrics_test_notification`.
//!
//! ## Simulação (testes manuais)
//! `TANDEM_SIMULATE=<arquivo.jsonl>`: cada linha `{"delay_ms": 3000, "event": "rate-limit",
//! "payload": {...}}` é emitida como evento global depois do atraso (acumulado). Serve para
//! testar alertas e notificações sem abrir conversas reais com o Claude.

use crate::error::{fail, CmdResult};
use crate::state::{self, blocking, lock};
use anyhow::{bail, Context, Result};
use chrono::{DateTime, Local, SecondsFormat, TimeZone, Utc};
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tandem_core::config::{Account, Config};
use tandem_core::metrics::aggregate::{self, Bucket, Filter, Granularity, Report, Sum};
use tandem_core::metrics::attribution::{Identities, Via};
use tandem_core::metrics::indexer::{self, parse_ts};
use tandem_core::metrics::limits::{self, kind_info, Anchor, Extra, LimitSource, Limits, Projection, Window};
use tandem_core::metrics::{diagnose, reconcile};
use tandem_core::paths;
use tandem_core::sessions;
use tandem_core::store::Store;
use tauri::{AppHandle, Emitter, Listener, Manager, Runtime};
use tauri_plugin_notification::NotificationExt;

/// Eventos deste módulo (emitidos ou ouvidos).
pub mod events {
    /// Fim de uma indexação. Payload: `{ "accounts": [..], "events": n, "duration_ms": n }`.
    pub const METRICS_UPDATED: &str = "metrics-updated";
    /// Limites de uma conta mudaram (cache ou ao vivo). Payload: `{ "account": "pessoal" }`.
    pub const LIMITS_UPDATED: &str = "limits-updated";
    /// Andamento da indexação. Payload: `{ account, files_done, files_total, bytes_read }`.
    pub const METRICS_PROGRESS: &str = "metrics-progress";
    /// (ouvido) `rate_limit_event` do CLI. Payload: `{ "account": "..", "raw": {..} }`.
    pub const RATE_LIMIT: &str = "rate-limit";
    /// (ouvido) Aba de chat precisa de atenção. Payload: `{ tab_id, account, kind, title }`.
    pub const CHAT_ATTENTION: &str = "chat-attention";
    /// Clique numa notificação. Payload: `{ "kind": "limits"|"done"|"permission", "account", "tab_id" }`.
    pub const NOTIFICATION_CLICKED: &str = "notification-clicked";
}

/// Reexportado do núcleo: a CLI e o app convertem o `rate_limit_event` do mesmo jeito.
pub use tandem_core::metrics::limits::limits_from_rate_limit;

/// Debounce dos pedidos de indexação.
const DEBOUNCE: Duration = Duration::from_millis(1500);
const DEBOUNCE_MAX: Duration = Duration::from_secs(5);
/// Cache de limites mais velho que isso aparece como "desatualizado".
const STALE_MIN: f64 = 5.0;
/// Máximo de itens nas listas ranqueadas enviadas à UI.
const MAX_ROWS: usize = 100;
/// Máximo de blocos de 5h enviados à UI (os mais recentes).
const MAX_BLOCKS: usize = 300;
/// Máximo de buckets ao preencher lacunas da série.
const MAX_BUCKETS: usize = 3000;

// ---------------------------------------------------------------------------
// Estado

/// Estado gerenciado do módulo.
pub struct Metrics {
    /// Conexão própria para consultas, snapshots ao vivo e preferências.
    store: Mutex<Store>,
    tx: Mutex<Sender<Job>>,
    status: Mutex<IndexStatus>,
    /// Watchers do `.claude.json` de cada conta.
    watchers: Mutex<Vec<RecommendedWatcher>>,
    /// Último `rate_limit_event` convertido por conta (guarda a severity, que o snapshot não tem).
    live: Mutex<HashMap<String, Limits>>,
}

/// Situação da indexação (`metrics_status`).
#[derive(Debug, Clone, Default, Serialize)]
pub struct IndexStatus {
    pub indexing: bool,
    /// Fim da última indexação (ms desde 1970; 0 = nunca).
    pub last_run_ms: i64,
    pub last_duration_ms: i64,
    /// Eventos novos lidos na última indexação.
    pub last_events: usize,
    /// Total de eventos de uso no banco.
    pub total_events: i64,
    pub last_error: Option<String>,
    /// Conta sendo indexada agora (vazio quando parado).
    pub account: String,
    pub files_done: usize,
    pub files_total: usize,
    pub bytes_read: u64,
    /// Eventos sem dono declarado (uso estimado pela pasta) e total, no banco.
    pub guessed_events: i64,
    /// Versão do esquema do índice (muda => reindexação completa automática).
    pub index_version: i64,
}

enum Job {
    /// Reindexar as contas (`None` = todas).
    Index(Option<Vec<String>>),
    /// Reler o `.claude.json` das contas (`None` = todas).
    Limits(Option<Vec<String>>),
}

/// Conjunto de contas pedido por vários jobs agrupados.
#[derive(Default)]
struct Scope {
    any: bool,
    all: bool,
    ids: BTreeSet<String>,
}

impl Scope {
    fn add(&mut self, a: Option<Vec<String>>) {
        self.any = true;
        match a {
            None => self.all = true,
            Some(v) => self.ids.extend(v),
        }
    }
    fn includes(&self, id: &str) -> bool {
        self.any && (self.all || self.ids.contains(id))
    }
}

fn metrics<R: Runtime>(app: &AppHandle<R>) -> tauri::State<'_, Metrics> {
    app.state::<Metrics>()
}

fn send<R: Runtime>(app: &AppHandle<R>, job: Job) {
    if let Some(m) = app.try_state::<Metrics>() {
        let _ = lock(&m.tx).send(job);
    }
}

/// Executa `f` com a conexão do módulo travada.
fn with_mstore<R: Runtime, T>(app: &AppHandle<R>, f: impl FnOnce(&Store) -> Result<T>) -> Result<T> {
    let m = metrics(app);
    let g = lock(&m.store);
    f(&g)
}

fn open_store() -> Result<Store> {
    let s = Store::open_default()?;
    // Duas conexões escrevem no mesmo banco (WAL): espera em vez de falhar com SQLITE_BUSY.
    s.conn.busy_timeout(Duration::from_secs(15))?;
    Ok(s)
}

// ---------------------------------------------------------------------------
// Thread do indexador

fn worker<R: Runtime>(app: AppHandle<R>, rx: Receiver<Job>) {
    let store = match open_store() {
        Ok(s) => s,
        Err(e) => {
            lock(&metrics(&app).status).last_error = Some(format!("{e:#}"));
            eprintln!("métricas: não deu para abrir o banco: {e:#}");
            return;
        }
    };
    while let Ok(first) = rx.recv() {
        let (mut idx, mut lim) = (Scope::default(), Scope::default());
        let mut take = |j: Job| match j {
            Job::Index(a) => idx.add(a),
            Job::Limits(a) => lim.add(a),
        };
        take(first);
        let started = Instant::now();
        loop {
            let left = DEBOUNCE_MAX.saturating_sub(started.elapsed());
            if left.is_zero() {
                break;
            }
            match rx.recv_timeout(DEBOUNCE.min(left)) {
                Ok(j) => take(j),
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
        run_jobs(&app, &store, &idx, &lim);
    }
}

fn run_jobs<R: Runtime>(app: &AppHandle<R>, store: &Store, idx: &Scope, lim: &Scope) {
    let cfg = state::config(app);
    let m = metrics(app);
    let t0 = Instant::now();
    let mut indexed = vec![];
    let mut new_events = 0;
    let mut error = None;
    if idx.any {
        lock(&m.status).indexing = true;
        for acc in cfg.accounts.iter().filter(|a| idx.includes(&a.id)) {
            // Progresso: a leitura inicial passa de 1 GB, então a interface precisa saber
            // que está andando (e os arquivos são lidos em paralelo pelo indexador).
            let report = |p: indexer::Progress| {
                {
                    let mut st = lock(&m.status);
                    st.account = p.account.clone();
                    st.files_done = p.files_done;
                    st.files_total = p.files_total;
                    st.bytes_read = p.bytes_read;
                }
                let _ = app.emit(
                    events::METRICS_PROGRESS,
                    json!({ "account": p.account, "files_done": p.files_done, "files_total": p.files_total, "bytes_read": p.bytes_read }),
                );
            };
            match indexer::index_account_with(store, acc, report) {
                Ok(st) => {
                    new_events += st.events;
                    indexed.push(acc.id.clone());
                }
                Err(e) => error = Some(format!("{}: {e:#}", acc.id)),
            }
        }
        let mut st = lock(&m.status);
        st.account = String::new();
        st.files_done = 0;
        st.files_total = 0;
    }
    let mut limits_done = vec![];
    for acc in cfg.accounts.iter().filter(|a| lim.includes(&a.id)) {
        let Some(l) = limits::read(acc) else { continue };
        let l = limits::canonicalize(store, l);
        if let Err(e) = limits::snapshot(store, &l) {
            error = Some(format!("snapshot {}: {e:#}", acc.id));
        }
        let live = lock(&m.live).get(&acc.id).cloned();
        if let Err(e) = check_alerts(app, store, &cfg, acc, live.as_ref()) {
            eprintln!("métricas: alertas de {}: {e:#}", acc.id);
        }
        limits_done.push(acc.id.clone());
    }
    let total: i64 = store.conn.query_row("SELECT count(*) FROM usage_events", [], |r| r.get(0)).unwrap_or(0);
    let guessed: i64 = store.conn.query_row("SELECT count(*) FROM usage_events WHERE via='folder'", [], |r| r.get(0)).unwrap_or(0);
    let dur = t0.elapsed().as_millis() as i64;
    {
        let mut st = lock(&m.status);
        st.indexing = false;
        st.total_events = total;
        st.guessed_events = guessed;
        st.index_version = tandem_core::store::INDEX_VERSION;
        if idx.any {
            st.last_run_ms = Utc::now().timestamp_millis();
            st.last_duration_ms = dur;
            st.last_events = new_events;
        }
        st.last_error = error;
    }
    if idx.any {
        let _ = app.emit(events::METRICS_UPDATED, json!({ "accounts": indexed, "events": new_events, "duration_ms": dur }));
    }
    for a in limits_done {
        let _ = app.emit(events::LIMITS_UPDATED, json!({ "account": a }));
    }
}

/// Observa o `.claude.json` de cada conta (a pasta-pai, sem recursão: o CLI regrava o arquivo).
fn rewatch_global<R: Runtime>(app: &AppHandle<R>) {
    let Some(m) = app.try_state::<Metrics>() else { return };
    let cfg = state::config(app);
    let tx = lock(&m.tx).clone();
    let mut list = vec![];
    for acc in &cfg.accounts {
        let file = acc.global_json();
        let Some(dir) = file.parent().filter(|d| d.is_dir()).map(Path::to_path_buf) else { continue };
        let target = paths::norm(&file.to_string_lossy());
        let (id, tx) = (acc.id.clone(), tx.clone());
        let w = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            let Ok(ev) = res else { return };
            if matches!(ev.kind, EventKind::Access(_)) {
                return;
            }
            if ev.paths.iter().any(|p| paths::norm(&p.to_string_lossy()) == target) {
                let _ = tx.send(Job::Limits(Some(vec![id.clone()])));
            }
        });
        match w {
            Ok(mut w) => match w.watch(&dir, RecursiveMode::NonRecursive) {
                Ok(()) => list.push(w),
                Err(e) => eprintln!("métricas: não deu para observar {}: {e}", dir.display()),
            },
            Err(e) => eprintln!("métricas: watcher: {e}"),
        }
    }
    *lock(&m.watchers) = list;
}

// ---------------------------------------------------------------------------
// Limites: conversão ao vivo, normalização e visão efetiva

/// Janela com a idade do dado e a origem.
#[derive(Debug, Clone, Serialize)]
pub struct WindowView {
    #[serde(flatten)]
    pub window: Window,
    /// "5h", "semanal", "semanal Opus"...
    pub short: String,
    /// Quando este % foi medido (ms).
    pub measured_ms: i64,
    /// Veio de um `rate_limit_event` (mais novo que o cache do CLI).
    pub live: bool,
    /// Origem do número: `cache` (cache do CLI) ou `live` (`rate_limit_event`).
    pub source: LimitSource,
    pub projection: Option<Projection>,
}

/// Limites de uma conta para o painel (`metrics_limits`).
#[derive(Debug, Clone, Serialize)]
pub struct AccountLimits {
    pub account: String,
    pub name: String,
    pub color: String,
    pub has_data: bool,
    pub other_identity: bool,
    /// `fetchedAtMs` do cache do CLI (0 = sem cache).
    pub fetched_ms: i64,
    /// Medição mais recente entre as janelas (cache ou ao vivo).
    pub updated_ms: i64,
    pub age_min: Option<f64>,
    /// Dado com mais de 5 min.
    pub stale: bool,
    pub windows: Vec<WindowView>,
    pub extra: Option<Extra>,
    pub breakdown: Vec<(String, f64)>,
}

fn account_limits(store: &Store, acc: &Account, live: Option<&Limits>, now: DateTime<Utc>) -> Result<AccountLimits> {
    let mut out = AccountLimits {
        account: acc.id.clone(),
        name: acc.name.clone(),
        color: acc.color.clone(),
        has_data: false,
        other_identity: false,
        fetched_ms: 0,
        updated_ms: 0,
        age_min: None,
        stale: true,
        windows: vec![],
        extra: None,
        breakdown: vec![],
    };
    let Some((l, meta)) = limits::effective(store, acc, live)? else { return Ok(out) };
    out.has_data = !l.windows.is_empty();
    out.other_identity = l.other_identity;
    out.fetched_ms = l.fetched_ms;
    out.extra = l.extra.clone();
    out.breakdown = l.breakdown.clone();
    for (w, (ms, source)) in l.windows.into_iter().zip(meta) {
        let measured = DateTime::from_timestamp_millis(ms).unwrap_or(now);
        let projection = (ms > 0).then(|| limits::project(store, &acc.id, &w, now, measured).ok()).flatten();
        out.updated_ms = out.updated_ms.max(ms);
        let (_, short, _) = kind_info(&w.kind);
        out.windows.push(WindowView { window: w, short, measured_ms: ms, live: source == LimitSource::Live, source, projection });
    }
    if out.updated_ms > 0 {
        let age = (now.timestamp_millis() - out.updated_ms) as f64 / 60_000.0;
        out.age_min = Some(age.max(0.0));
        out.stale = age > STALE_MIN;
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// Notificações

/// Tipos de notificação que o usuário pode ligar e desligar.
const PREF_KINDS: [&str; 3] = ["limits", "done", "permission"];

fn pref_enabled(store: &Store, kind: &str) -> bool {
    store.conn.query_row("SELECT enabled FROM notify_prefs WHERE kind=?1", params![kind], |r| r.get::<_, i64>(0)).map(|v| v != 0).unwrap_or(true)
}

fn set_pref(store: &Store, kind: &str, on: bool) -> Result<()> {
    store.conn.execute(
        "INSERT INTO notify_prefs(kind, enabled) VALUES (?1, ?2) ON CONFLICT(kind) DO UPDATE SET enabled=excluded.enabled",
        params![kind, on as i64],
    )?;
    Ok(())
}

/// Limites em vigor de uma conta (medição ao vivo, ou o cache do CLI), para quem está fora
/// deste módulo. É a mesma leitura que o painel de Consumo mostra.
pub fn current_limits<R: Runtime>(app: &AppHandle<R>, acc: &Account) -> Option<Limits> {
    let m = app.try_state::<Metrics>()?;
    let live = lock(&m.live).get(&acc.id).cloned();
    let store = lock(&m.store);
    limits::effective(&store, acc, live.as_ref()).ok().flatten().map(|(l, _)| l)
}

/// Notificação do Windows para outros módulos (o limite de consumo usa).
pub fn notify<R: Runtime>(app: &AppHandle<R>, title: &str, body: &str, extra: Value) {
    show_notification(app, title, body, extra);
}

fn show_notification<R: Runtime>(app: &AppHandle<R>, title: &str, body: &str, extra: Value) {
    if let Err(e) = app.notification().builder().title(title).body(body).extra("tandem", extra).show() {
        eprintln!("notificação: {e}");
    }
}

/// Horário local do reset: "14:10" (hoje), "ter 22:00" (próximos dias) ou "12/11 22:00".
fn reset_label(reset: Option<&str>, now: DateTime<Local>) -> String {
    let Some(t) = reset.and_then(parse_ts).and_then(|t| Local.timestamp_opt(t, 0).single()) else { return "?".into() };
    let days = (t.date_naive() - now.date_naive()).num_days();
    const DIAS: [&str; 7] = ["seg", "ter", "qua", "qui", "sex", "sáb", "dom"];
    match days {
        0 => t.format("%H:%M").to_string(),
        1..=6 => {
            use chrono::Datelike;
            format!("{} {}", DIAS[t.weekday().num_days_from_monday() as usize], t.format("%H:%M"))
        }
        _ => t.format("%d/%m %H:%M").to_string(),
    }
}

/// Texto do alerta de limite: "Conta Pessoal: 5h em 75% (reset 14:10)".
pub fn alert_text(account_name: &str, w: &Window, threshold: u8, now: DateTime<Local>) -> String {
    let (_, short, _) = kind_info(&w.kind);
    let reset = reset_label(w.resets_at.as_deref(), now);
    if threshold >= 100 {
        format!("Conta {account_name}: {short} atingiu o limite (reset {reset})")
    } else {
        format!("Conta {account_name}: {short} em {threshold}% (reset {reset})")
    }
}

/// Alertas dos limiares cruzados (uma vez por janela). 100% sempre alerta ("limite atingido").
fn check_alerts<R: Runtime>(app: &AppHandle<R>, store: &Store, cfg: &Config, acc: &Account, live: Option<&Limits>) -> Result<()> {
    if !pref_enabled(store, "limits") {
        return Ok(());
    }
    let Some((mut l, _)) = limits::effective(store, acc, live)? else { return Ok(()) };
    let now = Utc::now().timestamp();
    // Janela que já reiniciou depois da leitura: o % é velho, não alerta.
    l.windows.retain(|w| w.resets_at.as_deref().and_then(parse_ts).map_or(true, |r| r > now));
    let mut th: Vec<u8> = cfg.alerts.thresholds.iter().copied().filter(|t| (1..=100).contains(t)).collect();
    th.push(100);
    for (w, t) in limits::new_alerts(store, &l, &th)? {
        let body = alert_text(&acc.name, &w, t, Local::now());
        show_notification(app, "Limite de uso", &body, json!({ "kind": "limits", "account": acc.id }));
    }
    Ok(())
}

fn app_focused<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.webview_windows().values().any(|w| w.is_focused().unwrap_or(false))
}

#[derive(Debug, Deserialize)]
struct Attention {
    #[serde(default)]
    tab_id: Value,
    #[serde(default)]
    account: Option<String>,
    kind: String,
    #[serde(default)]
    title: Option<String>,
}

fn on_attention<R: Runtime>(app: &AppHandle<R>, payload: &str) {
    let a: Attention = match serde_json::from_str(payload) {
        Ok(a) => a,
        Err(e) => return eprintln!("chat-attention: payload inesperado: {e}"),
    };
    let head = match a.kind.as_str() {
        "done" => "Resposta pronta",
        "permission" => "Aprovação pendente",
        _ => return,
    };
    if app_focused(app) {
        return;
    }
    if !with_mstore(app, |s| Ok(pref_enabled(s, &a.kind))).unwrap_or(true) {
        return;
    }
    let cfg = state::config(app);
    let name = a.account.as_deref().and_then(|id| cfg.account(id)).map(|x| x.name.clone());
    let title = match &name {
        Some(n) => format!("{head} · {n}"),
        None => head.to_string(),
    };
    let body = a.title.clone().filter(|t| !t.trim().is_empty()).unwrap_or_else(|| "Conversa".into());
    show_notification(app, &title, &body, json!({ "kind": a.kind, "account": a.account, "tab_id": a.tab_id }));
}

#[derive(Debug, Deserialize)]
struct RateLimitPayload {
    account: String,
    raw: Value,
}

fn on_rate_limit<R: Runtime>(app: &AppHandle<R>, payload: &str) -> Result<()> {
    let p: RateLimitPayload = serde_json::from_str(payload).context("payload de rate-limit")?;
    let cfg = state::config(app);
    let Some(acc) = cfg.account(&p.account).cloned() else { bail!("conta desconhecida: {}", p.account) };
    let Some(l) = limits_from_rate_limit(&acc.id, &p.raw, Utc::now().timestamp_millis()) else { return Ok(()) };
    let m = metrics(app);
    {
        let store = lock(&m.store);
        let l = limits::canonicalize(&store, l);
        let prev = lock(&m.live).get(&acc.id).cloned();
        let saved = limits::save_live(&store, prev.as_ref(), &l)?;
        lock(&m.live)
            .insert(acc.id.clone(), if saved || prev.is_none() { l.clone() } else { Limits { fetched_ms: prev.unwrap().fetched_ms, ..l.clone() } });
        check_alerts(app, &store, &cfg, &acc, Some(&l))?;
    }
    let _ = app.emit(events::LIMITS_UPDATED, json!({ "account": acc.id }));
    Ok(())
}

/// Emite os eventos de `TANDEM_SIMULATE` (ver doc do módulo).
fn simulate<R: Runtime>(app: AppHandle<R>, file: PathBuf) {
    std::thread::spawn(move || {
        let Ok(text) = std::fs::read_to_string(&file) else {
            return eprintln!("simulação: não deu para ler {}", file.display());
        };
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
            std::thread::sleep(Duration::from_millis(v.get("delay_ms").and_then(Value::as_u64).unwrap_or(1000)));
            if let Some(ev) = v.get("event").and_then(Value::as_str) {
                let _ = app.emit(ev, v.get("payload").cloned().unwrap_or(Value::Null));
            }
        }
    });
}

// ---------------------------------------------------------------------------
// Filtro e relatório

/// Janelas de 5h reais conhecidas (cache, `rate_limit_event` e mensagens de limite),
/// já com a conta resolvida pela identidade.
fn five_hour_anchors(store: &Store, ids: &Identities) -> Result<Vec<Anchor>> {
    let resolve = |acct: &str, org: &str, folder: &str| -> String { ids.account_of(acct, org).map(String::from).unwrap_or_else(|| folder.into()) };
    limits::window_anchors(store, "five_hour", &resolve)
}

/// Filtro vindo da UI. `period`: "24h" | "7d" | "30d" | "90d" | "all" | "custom" (usa
/// `from`/`to`, unix segundos). Strings vazias valem como "sem filtro".
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ReportFilter {
    pub accounts: Option<Vec<String>>,
    pub project: Option<String>,
    pub session: Option<String>,
    pub model: Option<String>,
    pub period: Option<String>,
    pub from: Option<i64>,
    pub to: Option<i64>,
    /// Só eventos com dono declarado na transcrição (descarta palpite pela pasta).
    pub declared_only: bool,
}

fn non_empty(s: &Option<String>) -> Option<String> {
    s.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(String::from)
}

/// Período relativo -> `(from, to)` em unix segundos.
pub fn resolve_period(period: Option<&str>, from: Option<i64>, to: Option<i64>, now: i64) -> Result<(Option<i64>, Option<i64>)> {
    let back = |h: i64| Ok((Some(now - h * 3600), None));
    match period.unwrap_or("30d") {
        "24h" => back(24),
        "7d" => back(24 * 7),
        "30d" => back(24 * 30),
        "90d" => back(24 * 90),
        "all" => Ok((None, None)),
        "custom" => {
            if let (Some(f), Some(t)) = (from, to) {
                if t <= f {
                    bail!("intervalo inválido: o fim precisa ser depois do início");
                }
            }
            Ok((from, to))
        }
        p => bail!("período desconhecido: {p}"),
    }
}

impl ReportFilter {
    fn resolve(&self, now: i64) -> Result<Filter> {
        let (from, to) = resolve_period(self.period.as_deref(), self.from, self.to, now)?;
        Ok(Filter {
            accounts: self.accounts.clone().filter(|a| !a.is_empty()),
            project: non_empty(&self.project),
            session: non_empty(&self.session),
            model: non_empty(&self.model),
            from,
            to,
            declared_only: self.declared_only,
        })
    }
}

/// Próximo início de bucket depois de `start`.
fn next_bucket(start: i64, g: Granularity) -> i64 {
    // Passos um pouco maiores que a duração, renormalizados pelo `bucket_of` (lida com
    // meses de tamanhos diferentes e horário de verão).
    let step = match g {
        Granularity::Hour => 3600,
        Granularity::Day => 26 * 3600,
        Granularity::Week => 7 * 86400 + 2 * 3600,
        Granularity::Month => 32 * 86400,
    };
    aggregate::bucket_of(start + step, g).1
}

/// Preenche os buckets vazios entre `from` e `to` (gráfico sem "buracos").
pub fn fill_series(series: Vec<Bucket>, from: Option<i64>, to: i64, g: Granularity) -> Vec<Bucket> {
    let Some(first) = from.or(series.first().map(|b| b.start)) else { return series };
    let mut by_start: HashMap<i64, Bucket> = series.iter().cloned().map(|b| (b.start, b)).collect();
    let (label, mut cur) = aggregate::bucket_of(first, g);
    let mut out = vec![];
    let mut label = Some(label);
    while cur <= to {
        if out.len() >= MAX_BUCKETS {
            return series;
        }
        let b = by_start.remove(&cur).unwrap_or_else(|| Bucket {
            label: label.take().unwrap_or_else(|| aggregate::bucket_of(cur, g).0),
            start: cur,
            sum: Sum::default(),
        });
        out.push(b);
        let next = next_bucket(cur, g);
        if next <= cur {
            break;
        }
        cur = next;
        label = None;
    }
    // Buckets fora do intervalo (não deveria haver) não se perdem.
    out.extend(by_start.into_values());
    out.sort_by_key(|b| b.start);
    out
}

/// Dados de uma conversa para a tabela (abrir no chat).
#[derive(Debug, Clone, Serialize)]
pub struct SessionInfo {
    pub account: String,
    /// `.jsonl` principal da conversa.
    pub path: Option<String>,
    pub cwd: Option<String>,
    pub title: String,
    pub updated: Option<String>,
}

/// `.jsonl` principal a partir de um arquivo de subagente (`<sessão>/subagents/x.jsonl`).
fn main_session_file(file: &str) -> PathBuf {
    let p = PathBuf::from(file);
    let in_sub = p.parent().and_then(Path::file_name).is_some_and(|n| n == "subagents");
    if in_sub {
        if let Some(sess_dir) = p.parent().and_then(Path::parent) {
            return sess_dir.with_extension("jsonl");
        }
    }
    p
}

fn session_infos(store: &Store, cfg: &Config, ids: &[String], read_limit: usize) -> Result<HashMap<String, SessionInfo>> {
    let mut out = HashMap::new();
    let identities = Identities::load(cfg);
    let mut st = store.conn.prepare_cached(
        // Agrupado por arquivo: a mesma conversa pode existir em várias pastas de conta
        // (histórico copiado). A dona é a identidade declarada; a pasta é só o último recurso.
        "SELECT account, file, cwd, own_acct, own_org, via FROM usage_events WHERE session=?1
         GROUP BY account, file, cwd, own_acct, own_org, via
         ORDER BY (via = 'folder'), (file LIKE '%subagents%'), MAX(ts) DESC",
    )?;
    for (i, id) in ids.iter().enumerate() {
        let rows: Vec<(String, String, Option<String>, String, String, String)> = st
            .query_map(params![id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let pick = rows.first().map(|(source, file, cwd, own_acct, own_org, via)| {
            let acc = if Via::parse(via).declared() {
                identities.account_of(own_acct, own_org).map(String::from).unwrap_or_else(|| source.clone())
            } else {
                cwd.as_deref().map(|c| cfg.account_for(c).id.clone()).unwrap_or_else(|| source.clone())
            };
            (acc, file.clone(), cwd.clone())
        });
        let Some((acc, file, cwd)) = pick else { continue };
        let main = main_session_file(&file);
        let key = main.to_string_lossy().to_string();
        let mut meta = None;
        if let Ok(md) = std::fs::metadata(&main) {
            let (size, mtime) = (md.len() as i64, sessions::mtime_secs(&md));
            meta = store.cached_meta(&key, size, mtime)?.and_then(|j| serde_json::from_str::<sessions::SessionMeta>(&j).ok());
            if meta.is_none() && i < read_limit {
                if let Ok(m) = sessions::read_meta(&acc, &main) {
                    let _ = store.put_meta(&key, size, mtime, &serde_json::to_string(&m)?);
                    meta = Some(m);
                }
            }
        }
        let custom = crate::projects::get_ui(store, &acc, id).ok().and_then(|u| u.title);
        let title = custom.or_else(|| meta.as_ref().map(|m| m.display_title())).unwrap_or_else(|| format!("Conversa {}", &id[..8.min(id.len())]));
        out.insert(
            id.clone(),
            SessionInfo {
                account: acc,
                path: main.is_file().then_some(key),
                cwd: cwd.or_else(|| meta.as_ref().and_then(|m| m.cwd.clone())),
                title,
                updated: meta.and_then(|m| m.updated),
            },
        );
    }
    Ok(out)
}

/// Resposta de `metrics_report`: o `Report` do núcleo (listas cortadas) e extras para a UI.
#[derive(Debug, Clone, Serialize)]
pub struct ReportOut {
    #[serde(flatten)]
    pub report: Report,
    /// Intervalo efetivo (unix s). `from` = `None` em "tudo".
    pub from: Option<i64>,
    pub to: i64,
    pub granularity: Granularity,
    /// Conversas das listas (título, caminho e pasta para abrir no chat).
    pub sessions_info: HashMap<String, SessionInfo>,
    /// Tamanho real das listas antes do corte.
    pub counts: HashMap<String, usize>,
    pub generated_ms: i64,
}

fn build_report(store: &Store, cfg: &Config, f: &ReportFilter, g: Granularity) -> Result<(Report, Filter, i64)> {
    let now = Utc::now().timestamp();
    let filter = f.resolve(now)?;
    for a in filter.accounts.iter().flatten() {
        if cfg.account(a).is_none() {
            bail!("conta '{a}' não existe");
        }
    }
    let mut r = aggregate::build(store, cfg, &filter, g)?;
    let to = filter.to.unwrap_or(now).min(now);
    let from = filter.from.or(r.first_ts);
    r.series = fill_series(std::mem::take(&mut r.series), from, to, g);
    Ok((r, filter, to))
}

fn report_out(store: &Store, cfg: &Config, f: &ReportFilter, g: Granularity) -> Result<ReportOut> {
    let (mut r, filter, to) = build_report(store, cfg, f, g)?;
    let mut counts = HashMap::new();
    counts.insert("sessions".into(), r.by_session.len());
    counts.insert("projects".into(), r.by_project.len());
    counts.insert("blocks".into(), r.blocks.len());
    counts.insert("tools".into(), r.tools.len());
    r.by_session.truncate(MAX_ROWS);
    r.by_project.truncate(MAX_ROWS);
    r.tools.truncate(MAX_ROWS);
    if r.blocks.len() > MAX_BLOCKS {
        r.blocks.drain(..r.blocks.len() - MAX_BLOCKS);
    }
    let mut ids: Vec<String> = r.by_session.iter().map(|(s, _)| s.clone()).collect();
    if let Some((s, _)) = &r.peaks.session {
        if !ids.contains(s) {
            ids.push(s.clone());
        }
    }
    let sessions_info = session_infos(store, cfg, &ids, 40)?;
    Ok(ReportOut { report: r, from: filter.from, to, granularity: g, sessions_info, counts, generated_ms: Utc::now().timestamp_millis() })
}

// ---------------------------------------------------------------------------
// Exportação

#[derive(Debug, Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum ExportTable {
    Series,
    Projects,
    Models,
    Sessions,
    Blocks,
    Accounts,
    Tools,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum ExportFormat {
    Csv,
    Json,
}

impl ExportTable {
    fn slug(self) -> &'static str {
        match self {
            Self::Series => "serie",
            Self::Projects => "projetos",
            Self::Models => "modelos",
            Self::Sessions => "conversas",
            Self::Blocks => "blocos-5h",
            Self::Accounts => "contas",
            Self::Tools => "ferramentas",
        }
    }
}

/// Célula de uma tabela exportada.
#[derive(Debug, Clone, PartialEq)]
pub enum Cell {
    S(String),
    I(i64),
    F(f64),
    B(bool),
    Null,
}

impl Cell {
    fn csv(&self) -> String {
        match self {
            Cell::S(s) => {
                if s.contains([',', '"', '\n', '\r']) {
                    format!("\"{}\"", s.replace('"', "\"\""))
                } else {
                    s.clone()
                }
            }
            Cell::I(i) => i.to_string(),
            Cell::F(f) => format!("{}", (f * 1e6).round() / 1e6),
            Cell::B(b) => b.to_string(),
            Cell::Null => String::new(),
        }
    }
    fn json(&self) -> Value {
        match self {
            Cell::S(s) => json!(s),
            Cell::I(i) => json!(i),
            Cell::F(f) => json!((f * 1e6).round() / 1e6),
            Cell::B(b) => json!(b),
            Cell::Null => Value::Null,
        }
    }
}

/// `new_tokens` é o número principal (entrada + saída + escrita de cache);
/// `total` continua sendo tudo que a API processou, para quem já lia essa coluna.
const SUM_COLS: [&str; 11] = [
    "input",
    "output",
    "thinking",
    "cache_write_5m",
    "cache_write_1h",
    "cache_read",
    "new_tokens",
    "total",
    "requests",
    "cost_usd",
    "cache_hit_ratio",
];

fn sum_cells(s: &Sum) -> Vec<Cell> {
    let t = &s.tokens;
    vec![
        Cell::I(t.input as i64),
        Cell::I(t.output as i64),
        Cell::I(t.thinking as i64),
        Cell::I(t.cache_write_5m as i64),
        Cell::I(t.cache_write_1h as i64),
        Cell::I(t.cache_read as i64),
        Cell::I(t.new_tokens() as i64),
        Cell::I(t.processed() as i64),
        Cell::I(s.requests as i64),
        Cell::F(s.cost_usd),
        Cell::F(t.cache_hit_ratio()),
    ]
}

fn local_iso(ts: i64) -> Cell {
    match Local.timestamp_opt(ts, 0).single() {
        Some(d) => Cell::S(d.to_rfc3339_opts(SecondsFormat::Secs, false)),
        None => Cell::Null,
    }
}

/// Cabeçalho e linhas da tabela escolhida.
pub fn export_rows(r: &Report, info: &HashMap<String, SessionInfo>, t: ExportTable) -> (Vec<String>, Vec<Vec<Cell>>) {
    let head = |cols: &[&str]| -> Vec<String> { cols.iter().chain(SUM_COLS.iter()).map(|s| s.to_string()).collect() };
    let named = |rows: &[(String, Sum)]| -> Vec<Vec<Cell>> {
        rows.iter().map(|(n, s)| std::iter::once(Cell::S(n.clone())).chain(sum_cells(s)).collect()).collect()
    };
    match t {
        ExportTable::Series => (
            head(&["bucket", "start"]),
            r.series.iter().map(|b| [Cell::S(b.label.clone()), local_iso(b.start)].into_iter().chain(sum_cells(&b.sum)).collect()).collect(),
        ),
        ExportTable::Projects => (head(&["project"]), named(&r.by_project)),
        ExportTable::Models => (head(&["model"]), named(&r.by_model)),
        ExportTable::Accounts => (head(&["account"]), named(&r.by_account)),
        ExportTable::Sessions => (
            head(&["session", "account", "title", "project"]),
            r.by_session
                .iter()
                .map(|(id, s)| {
                    let i = info.get(id);
                    [
                        Cell::S(id.clone()),
                        i.map_or(Cell::Null, |i| Cell::S(i.account.clone())),
                        i.map_or(Cell::Null, |i| Cell::S(i.title.clone())),
                        i.and_then(|i| i.cwd.clone()).map_or(Cell::Null, Cell::S),
                    ]
                    .into_iter()
                    .chain(sum_cells(s))
                    .collect()
                })
                .collect(),
        ),
        ExportTable::Blocks => (
            head(&["account", "start", "end", "first", "last", "active", "burn_per_min", "projected_total", "anchored", "window_source"]),
            r.blocks
                .iter()
                .map(|b| {
                    [
                        Cell::S(b.account.clone()),
                        local_iso(b.start),
                        local_iso(b.end),
                        local_iso(b.first),
                        local_iso(b.last),
                        Cell::B(b.active),
                        Cell::F(b.burn_per_min),
                        b.projected_total.map_or(Cell::Null, |v| Cell::I(v as i64)),
                        Cell::B(b.anchored),
                        Cell::S(b.source.clone()),
                    ]
                    .into_iter()
                    .chain(sum_cells(&b.sum))
                    .collect()
                })
                .collect(),
        ),
        ExportTable::Tools => {
            (vec!["tool".into(), "calls".into()], r.tools.iter().map(|(n, c)| vec![Cell::S(n.clone()), Cell::I(*c as i64)]).collect())
        }
    }
}

/// CSV (RFC 4180, separador vírgula, ponto decimal, CRLF) ou JSON (lista de objetos).
pub fn render_export(head: &[String], rows: &[Vec<Cell>], fmt: ExportFormat) -> String {
    match fmt {
        ExportFormat::Csv => {
            let mut s = head.iter().map(|h| Cell::S(h.clone()).csv()).collect::<Vec<_>>().join(",");
            s.push_str("\r\n");
            for r in rows {
                s.push_str(&r.iter().map(Cell::csv).collect::<Vec<_>>().join(","));
                s.push_str("\r\n");
            }
            s
        }
        ExportFormat::Json => {
            let list: Vec<Value> = rows.iter().map(|r| Value::Object(head.iter().cloned().zip(r.iter().map(Cell::json)).collect())).collect();
            serde_json::to_string_pretty(&list).unwrap_or_else(|_| "[]".into())
        }
    }
}

fn default_export_path(t: ExportTable, fmt: ExportFormat) -> PathBuf {
    let dl = paths::home().join("Downloads");
    let dir = if dl.is_dir() { dl } else { paths::home() };
    let ext = if fmt == ExportFormat::Csv { "csv" } else { "json" };
    dir.join(format!("tandem-{}-{}.{ext}", t.slug(), Local::now().format("%Y%m%d-%H%M")))
}

// ---------------------------------------------------------------------------
// Comandos

/// Relatório completo para o painel. `granularity`: "hour" | "day" | "week" | "month" (padrão "day").
#[tauri::command(rename_all = "snake_case")]
pub async fn metrics_report<R: Runtime>(app: AppHandle<R>, filter: Option<ReportFilter>, granularity: Option<Granularity>) -> CmdResult<ReportOut> {
    let cfg = state::config(&app);
    let (f, g) = (filter.unwrap_or_default(), granularity.unwrap_or(Granularity::Day));
    blocking(move || with_mstore(&app, |s| report_out(s, &cfg, &f, g))).await
}

/// Limites efetivos (cache + ao vivo) e projeções de cada conta, na ordem da configuração.
#[tauri::command(rename_all = "snake_case")]
pub async fn metrics_limits<R: Runtime>(app: AppHandle<R>) -> CmdResult<Vec<AccountLimits>> {
    let cfg = state::config(&app);
    blocking(move || {
        let live = lock(&metrics(&app).live).clone();
        with_mstore(&app, |s| {
            let now = Utc::now();
            cfg.accounts.iter().map(|a| account_limits(s, a, live.get(&a.id), now)).collect()
        })
    })
    .await
}

/// Ponto do histórico de limites.
#[derive(Debug, Clone, Serialize)]
pub struct SnapPoint {
    pub account: String,
    pub kind: String,
    pub ms: i64,
    pub percent: f64,
    pub resets_at: Option<String>,
}

/// Snapshots de limites (`five_hour`, `seven_day`...) no intervalo, para o gráfico de %.
#[tauri::command(rename_all = "snake_case")]
pub async fn metrics_limit_history<R: Runtime>(
    app: AppHandle<R>,
    accounts: Option<Vec<String>>,
    period: Option<String>,
    from: Option<i64>,
    to: Option<i64>,
) -> CmdResult<Vec<SnapPoint>> {
    blocking(move || {
        let (from, to) = resolve_period(period.as_deref(), from, to, Utc::now().timestamp())?;
        with_mstore(&app, |s| {
            let mut st = s.conn.prepare(
                "SELECT account, kind, fetched_ms, percent, resets_at FROM limit_snapshots
                 WHERE fetched_ms >= ?1 AND fetched_ms < ?2 ORDER BY fetched_ms",
            )?;
            let lo = from.map_or(0, |f| f * 1000);
            let hi = to.map_or(i64::MAX, |t| t * 1000);
            let rows = st.query_map(params![lo, hi], |r| {
                Ok(SnapPoint { account: r.get(0)?, kind: r.get(1)?, ms: r.get(2)?, percent: r.get(3)?, resets_at: r.get(4)? })
            })?;
            let mut out = vec![];
            for p in rows {
                let p = p?;
                if accounts.as_ref().map_or(true, |a| a.is_empty() || a.contains(&p.account)) {
                    out.push(p);
                }
            }
            Ok(out)
        })
    })
    .await
}

/// Linha da comparação entre contas.
#[derive(Debug, Clone, Serialize)]
pub struct CompareRow {
    /// Id da conta, ou "total".
    pub account: String,
    pub name: String,
    pub color: String,
    pub total: Sum,
    pub sessions: usize,
    pub cache_hit_ratio: f64,
    pub web_search: u64,
    pub web_fetch: u64,
    pub averages: aggregate::Averages,
    pub peaks: aggregate::Peaks,
    pub first_ts: Option<i64>,
    pub last_ts: Option<i64>,
    pub top_model: Option<String>,
    pub top_project: Option<String>,
}

fn compare_row(id: &str, name: &str, color: &str, r: &Report) -> CompareRow {
    CompareRow {
        account: id.into(),
        name: name.into(),
        color: color.into(),
        total: r.total.clone(),
        sessions: r.sessions,
        cache_hit_ratio: r.cache_hit_ratio,
        web_search: r.web_search,
        web_fetch: r.web_fetch,
        averages: r.averages.clone(),
        peaks: r.peaks.clone(),
        first_ts: r.first_ts,
        last_ts: r.last_ts,
        top_model: r.by_model.first().map(|x| x.0.clone()),
        top_project: r.by_project.first().map(|x| x.0.clone()),
    }
}

/// Totais e médias por conta lado a lado, mais a linha "total" (soma das escolhidas).
/// `accounts` vazio = todas. `period` como em `metrics_report`.
#[tauri::command(rename_all = "snake_case")]
pub async fn metrics_compare<R: Runtime>(
    app: AppHandle<R>,
    accounts: Option<Vec<String>>,
    period: Option<String>,
    from: Option<i64>,
    to: Option<i64>,
) -> CmdResult<Vec<CompareRow>> {
    let cfg = state::config(&app);
    blocking(move || {
        let now = Utc::now().timestamp();
        let (from, to) = resolve_period(period.as_deref(), from, to, now)?;
        let ids: Vec<String> = match accounts.filter(|a| !a.is_empty()) {
            Some(a) => a,
            None => cfg.accounts.iter().map(|a| a.id.clone()).collect(),
        };
        let pricing = tandem_core::metrics::pricing::Pricing::load();
        let identities = Identities::load(&cfg);
        with_mstore(&app, |s| {
            let base = Filter { accounts: Some(ids.clone()), from, to, ..Default::default() };
            let events = aggregate::load_events_with(s, &cfg, &identities, &base)?;
            let anchors = five_hour_anchors(s, &identities)?;
            let mut out = vec![];
            for id in &ids {
                let Some(acc) = cfg.account(id) else { continue };
                let evs: Vec<_> = events.iter().filter(|e| &e.account == id).cloned().collect();
                let r = aggregate::report(&evs, vec![], Granularity::Day, &pricing, now, (from, to), &anchors, &identities);
                out.push(compare_row(id, &acc.name, &acc.color, &r));
            }
            let r = aggregate::report(&events, vec![], Granularity::Day, &pricing, now, (from, to), &anchors, &identities);
            out.push(compare_row("total", "Total", "#94a3b8", &r));
            Ok(out)
        })
    })
    .await
}

/// Projeto ou modelo disponível para os filtros.
#[derive(Debug, Clone, Serialize)]
pub struct Facet {
    pub value: String,
    pub account: Option<String>,
    pub total: u64,
}

/// Valores para os filtros (projetos e modelos com uso registrado), do maior para o menor.
#[tauri::command(rename_all = "snake_case")]
pub async fn metrics_facets<R: Runtime>(app: AppHandle<R>, accounts: Option<Vec<String>>) -> CmdResult<Value> {
    let cfg = state::config(&app);
    blocking(move || {
        with_mstore(&app, |s| {
            // Soma por (procedência, dono declarado, pasta, modelo): a conta é resolvida aqui,
            // igual ao relatório, para os filtros mostrarem o que o painel vai mostrar.
            let mut st = s.conn.prepare(
                "SELECT account, own_acct, own_org, via, cwd, model, SUM(input+output+cache_w5m+cache_w1h) FROM usage_events
                 GROUP BY account, own_acct, own_org, via, cwd, model",
            )?;
            let rows: Vec<(String, String, String, String, Option<String>, Option<String>, i64)> = st
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)))?
                .collect::<rusqlite::Result<_>>()?;
            let identities = Identities::load(&cfg);
            let mut projects: HashMap<String, Facet> = HashMap::new();
            let mut models: HashMap<String, u64> = HashMap::new();
            for (source, own_acct, own_org, via, cwd, model, total) in rows {
                let acc = if Via::parse(&via).declared() {
                    identities.account_of(&own_acct, &own_org).map(String::from).unwrap_or(source)
                } else {
                    cwd.as_deref().map(|c| cfg.account_for(c).id.clone()).unwrap_or(source)
                };
                if accounts.as_ref().is_some_and(|a| !a.is_empty() && !a.contains(&acc)) {
                    continue;
                }
                if let Some(c) = cwd {
                    let e = projects.entry(paths::norm(&c)).or_insert(Facet { value: c, account: Some(acc.clone()), total: 0 });
                    e.total += total as u64;
                }
                if let Some(m) = model {
                    *models.entry(m).or_default() += total as u64;
                }
            }
            let mut p: Vec<Facet> = projects.into_values().collect();
            p.sort_by(|a, b| b.total.cmp(&a.total));
            let mut m: Vec<Facet> = models.into_iter().map(|(value, total)| Facet { value, account: None, total }).collect();
            m.sort_by(|a, b| b.total.cmp(&a.total));
            Ok(json!({ "projects": p, "models": m }))
        })
    })
    .await
}

/// Grava a tabela escolhida em CSV/JSON. `path` vazio = `~/Downloads/tandem-<tabela>-<data>.<ext>`.
/// Devolve o caminho gravado.
#[tauri::command(rename_all = "snake_case")]
pub async fn metrics_export<R: Runtime>(
    app: AppHandle<R>,
    filter: Option<ReportFilter>,
    granularity: Option<Granularity>,
    table: ExportTable,
    format: ExportFormat,
    path: Option<String>,
) -> CmdResult<String> {
    let cfg = state::config(&app);
    let (f, g) = (filter.unwrap_or_default(), granularity.unwrap_or(Granularity::Day));
    blocking(move || {
        let dest = match non_empty(&path) {
            Some(p) => {
                let p = paths::expand_home(&p);
                if !p.is_absolute() {
                    bail!("informe um caminho completo (ex.: C:\\Users\\voce\\Downloads\\consumo.csv)");
                }
                p
            }
            None => default_export_path(table, format),
        };
        if let Some(dir) = dest.parent() {
            if !dir.is_dir() {
                bail!("a pasta {} não existe", dir.display());
            }
        }
        let text = with_mstore(&app, |s| {
            let (r, _, _) = build_report(s, &cfg, &f, g)?;
            let info = if table == ExportTable::Sessions {
                let ids: Vec<String> = r.by_session.iter().map(|x| x.0.clone()).collect();
                session_infos(s, &cfg, &ids, 0)?
            } else {
                HashMap::new()
            };
            let (head, rows) = export_rows(&r, &info, table);
            Ok(render_export(&head, &rows, format))
        })?;
        std::fs::write(&dest, text).with_context(|| format!("gravando {}", dest.display()))?;
        Ok(dest.to_string_lossy().into_owned())
    })
    .await
}

/// Preferências de alerta e notificação.
#[derive(Debug, Clone, Serialize)]
pub struct Prefs {
    pub thresholds: Vec<u8>,
    pub notify_limits: bool,
    pub notify_done: bool,
    pub notify_permission: bool,
}

fn read_prefs<R: Runtime>(app: &AppHandle<R>) -> Result<Prefs> {
    let thresholds = state::config(app).alerts.thresholds;
    with_mstore(app, |s| {
        Ok(Prefs {
            thresholds,
            notify_limits: pref_enabled(s, "limits"),
            notify_done: pref_enabled(s, "done"),
            notify_permission: pref_enabled(s, "permission"),
        })
    })
}

#[tauri::command(rename_all = "snake_case")]
pub async fn metrics_get_prefs<R: Runtime>(app: AppHandle<R>) -> CmdResult<Prefs> {
    blocking(move || read_prefs(&app)).await
}

/// Liga/desliga cada tipo de notificação (`None` = não muda). Fica no SQLite (`notify_prefs`).
#[tauri::command(rename_all = "snake_case")]
pub async fn metrics_set_prefs<R: Runtime>(
    app: AppHandle<R>,
    notify_limits: Option<bool>,
    notify_done: Option<bool>,
    notify_permission: Option<bool>,
) -> CmdResult<Prefs> {
    blocking(move || {
        with_mstore(&app, |s| {
            for (k, v) in PREF_KINDS.iter().zip([notify_limits, notify_done, notify_permission]) {
                if let Some(v) = v {
                    set_pref(s, k, v)?;
                }
            }
            Ok(())
        })?;
        read_prefs(&app)
    })
    .await
}

/// Normaliza os limiares: 1 a 100, sem repetidos, em ordem.
pub fn normalize_thresholds(v: &[u8]) -> Result<Vec<u8>> {
    let mut t: Vec<u8> = v.to_vec();
    if let Some(bad) = t.iter().find(|x| !(1..=100).contains(*x)) {
        bail!("limiar inválido: {bad} (use de 1 a 100)");
    }
    t.sort_unstable();
    t.dedup();
    if t.len() > 10 {
        bail!("no máximo 10 limiares");
    }
    Ok(t)
}

/// Limiares de alerta (% das janelas). Grava em `config.toml` (`[alerts] thresholds`).
#[tauri::command(rename_all = "snake_case")]
pub async fn metrics_set_thresholds<R: Runtime>(app: AppHandle<R>, thresholds: Vec<u8>) -> CmdResult<Prefs> {
    let t = normalize_thresholds(&thresholds)?;
    blocking(move || {
        state::mutate_config(&app, |c| {
            c.alerts.thresholds = t;
            Ok(())
        })?;
        read_prefs(&app)
    })
    .await
}

/// Conferência do índice contra o `cost-state` que o próprio CLI grava em cada conversa.
/// `tolerance` é a diferença relativa aceita (padrão 1%).
#[tauri::command(rename_all = "snake_case")]
pub async fn metrics_diagnose<R: Runtime>(app: AppHandle<R>, tolerance: Option<f64>, worst: Option<usize>) -> CmdResult<diagnose::Diagnosis> {
    let cfg = state::config(&app);
    blocking(move || with_mstore(&app, |s| diagnose::run(s, &cfg, tolerance.unwrap_or(0.01), worst.unwrap_or(20)))).await
}

/// Reconciliação plano × tokens de uma conta: quanto de plano cada milhão de tokens consome,
/// com r², erro médio e nível de confiança. Com `project`, estima o % da janela daquele projeto.
#[tauri::command(rename_all = "snake_case")]
pub async fn metrics_plan<R: Runtime>(
    app: AppHandle<R>,
    account: String,
    kind: Option<String>,
    project: Option<String>,
    period: Option<String>,
) -> CmdResult<Value> {
    let cfg = state::config(&app);
    blocking(move || {
        let kind = kind.unwrap_or_else(|| "five_hour".into());
        if cfg.account(&account).is_none() {
            bail!("conta '{account}' não existe");
        }
        let (from, to) = resolve_period(period.as_deref().or(Some("7d")), None, None, Utc::now().timestamp())?;
        let identities = Identities::load(&cfg);
        with_mstore(&app, |s| {
            let rec = reconcile::reconcile(s, &cfg, &account, &kind)?;
            let share = match non_empty(&project) {
                Some(p) => {
                    let f = Filter { accounts: Some(vec![account.clone()]), project: Some(p), from, to, ..Default::default() };
                    let evs = aggregate::load_events_with(s, &cfg, &identities, &f)?;
                    let tokens: u64 = evs.iter().map(|e| e.tokens.new_tokens()).sum();
                    rec.share_of(&evs).map(|(percent, margin)| json!({ "percent": percent, "margin": margin, "new_tokens": tokens }))
                }
                None => None,
            };
            Ok(json!({ "reconciliation": rec, "project_share": share }))
        })
    })
    .await
}

/// Pede reindexação de todas as contas e releitura dos limites (resultado em `metrics-updated`).
/// Com `full = true`, apaga o índice antes (é o que fazer quando a lógica de atribuição muda;
/// na prática isso já acontece sozinho quando `INDEX_VERSION` sobe).
#[tauri::command(rename_all = "snake_case")]
pub async fn metrics_reindex<R: Runtime>(app: AppHandle<R>, full: Option<bool>) -> CmdResult<()> {
    if full == Some(true) {
        with_mstore(&app, |s| s.reset_index()).map_err(|e| fail(format!("{e:#}")))?;
    }
    lock(&metrics(&app).status).indexing = true;
    send(&app, Job::Index(None));
    send(&app, Job::Limits(None));
    Ok(())
}

#[tauri::command(rename_all = "snake_case")]
pub async fn metrics_status<R: Runtime>(app: AppHandle<R>) -> CmdResult<IndexStatus> {
    Ok(lock(&metrics(&app).status).clone())
}

/// Mostra uma notificação de teste (botão nas preferências).
#[tauri::command(rename_all = "snake_case")]
pub async fn metrics_test_notification<R: Runtime>(app: AppHandle<R>) -> CmdResult<()> {
    app.notification()
        .builder()
        .title("Tandem")
        .body("Notificações funcionando.")
        .extra("tandem", json!({ "kind": "test" }))
        .show()
        .map_err(|e| fail(format!("notificação: {e}")))
}

// ---------------------------------------------------------------------------
// Setup

/// Estado, thread do indexador, watchers do `.claude.json` e ouvintes de eventos.
pub fn setup<R: Runtime>(app: &mut tauri::App<R>) -> anyhow::Result<()> {
    let (tx, rx) = mpsc::channel::<Job>();
    app.manage(Metrics {
        store: Mutex::new(open_store()?),
        tx: Mutex::new(tx),
        status: Mutex::new(IndexStatus { indexing: true, ..Default::default() }),
        watchers: Mutex::new(vec![]),
        live: Mutex::new(HashMap::new()),
    });
    let handle = app.handle().clone();
    {
        let h = handle.clone();
        std::thread::Builder::new().name("duo-metrics".into()).spawn(move || worker(h, rx))?;
    }
    send(&handle, Job::Index(None));
    send(&handle, Job::Limits(None));
    rewatch_global(&handle);

    // Conversas mudaram: reindexa as contas afetadas (lista vazia = todas).
    let h = handle.clone();
    app.listen_any(state::events::SESSIONS_CHANGED, move |e| {
        let accounts = serde_json::from_str::<Value>(e.payload())
            .ok()
            .and_then(|v| v.get("accounts").and_then(Value::as_array).cloned())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect::<Vec<_>>())
            .filter(|a| !a.is_empty());
        send(&h, Job::Index(accounts));
    });
    // Contas mudaram: refaz os watchers e relê tudo.
    let h = handle.clone();
    app.listen_any(state::events::CONFIG_CHANGED, move |_| {
        rewatch_global(&h);
        send(&h, Job::Index(None));
        send(&h, Job::Limits(None));
    });
    let h = handle.clone();
    app.listen_any(events::RATE_LIMIT, move |e| {
        let (h, payload) = (h.clone(), e.payload().to_string());
        tauri::async_runtime::spawn_blocking(move || {
            if let Err(e) = on_rate_limit(&h, &payload) {
                eprintln!("rate-limit: {e:#}");
            }
        });
    });
    let h = handle.clone();
    app.listen_any(events::CHAT_ATTENTION, move |e| {
        let (h, payload) = (h.clone(), e.payload().to_string());
        tauri::async_runtime::spawn_blocking(move || on_attention(&h, &payload));
    });

    // Clique na notificação: traz a janela para frente e avisa a UI.
    let h = handle.clone();
    let _ = app.notification().on_action(move |a| {
        if a.action_id() != "tap" {
            return;
        }
        // A principal pode ter sido fechada com uma janela de aba solta ainda aberta.
        if let Some(w) = h.get_webview_window("main").or_else(|| h.webview_windows().into_values().next()) {
            let _ = w.unminimize();
            let _ = w.show();
            let _ = w.set_focus();
        }
        let extra = a.notification().and_then(|n| n.extra().get("tandem").cloned()).unwrap_or(Value::Null);
        let _ = h.emit(events::NOTIFICATION_CLICKED, extra);
    });

    if let Ok(f) = std::env::var("TANDEM_SIMULATE") {
        simulate(handle, PathBuf::from(f));
    }
    Ok(())
}

command_group!(
    metrics_diagnose,
    metrics_plan,
    metrics_report,
    metrics_limits,
    metrics_limit_history,
    metrics_compare,
    metrics_facets,
    metrics_export,
    metrics_get_prefs,
    metrics_set_prefs,
    metrics_set_thresholds,
    metrics_reindex,
    metrics_status,
    metrics_test_notification,
);

#[cfg(test)]
mod tests {
    use super::*;
    use tandem_core::metrics::Tokens;

    fn fixture_event() -> Value {
        // Linha real de `tests/fixtures/live_simple.jsonl` (campo `msg`).
        json!({"rate_limit_info":{"isUsingOverage":false,"overageDisabledReason":"out_of_credits","overageEnabled":true,
            "overageStatus":"rejected","rateLimitType":"seven_day","resetsAt":1794434400,"status":"allowed_warning",
            "surpassedThreshold":0.75,"unifiedWindows":{"five_hour":{"resetsAt":1794197400,"status":"allowed","utilization":0.82},
            "seven_day":{"resetsAt":1794434400,"status":"allowed_warning","surpassedThreshold":0.75,"utilization":0.92}},
            "utilization":0.92},"session_id":"f5881d7b","type":"rate_limit_event","uuid":"447ec953"})
    }

    #[test]
    fn converts_rate_limit_event() {
        let l = limits_from_rate_limit("pessoal", &fixture_event(), 1_794_190_000_000).unwrap();
        assert_eq!(l.account, "pessoal");
        assert_eq!(l.fetched_ms, 1_794_190_000_000);
        assert!(!l.other_identity);
        assert_eq!(l.windows.len(), 2);
        let five = &l.windows[0];
        assert_eq!(five.kind, "five_hour");
        assert_eq!(five.percent, 82.0);
        assert_eq!(five.hours, 5.0);
        assert_eq!(five.severity.as_deref(), Some("normal"));
        assert_eq!(five.resets_at.as_deref(), Some("2026-11-09T04:10:00+00:00"));
        let week = &l.windows[1];
        assert_eq!((week.kind.as_str(), week.percent, week.hours), ("seven_day", 92.0, 168.0));
        assert_eq!(week.severity.as_deref(), Some("warning"));
        assert_eq!(parse_ts(week.resets_at.as_deref().unwrap()), Some(1794434400));

        // Só o `rate_limit_info`, sem `unifiedWindows`: usa a janela do topo.
        let only = json!({"rateLimitType":"five_hour","utilization":0.5,"resetsAt":1794197400,"status":"rejected"});
        let l = limits_from_rate_limit("a", &only, 1).unwrap();
        assert_eq!(l.windows.len(), 1);
        assert_eq!((l.windows[0].percent, l.windows[0].severity.as_deref()), (50.0, Some("critical")));
        // Sem utilization: nada a gravar.
        assert!(limits_from_rate_limit("a", &json!({"rate_limit_info":{"status":"allowed"}}), 1).is_none());
    }

    #[test]
    fn every_fixture_rate_limit_event_converts() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/tandem-core/tests/fixtures");
        let mut n = 0;
        for f in std::fs::read_dir(dir).unwrap().flatten() {
            for line in std::fs::read_to_string(f.path()).unwrap().lines() {
                let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
                let msg = v.get("msg").unwrap_or(&v);
                if msg.get("type").and_then(Value::as_str) == Some("rate_limit_event") {
                    let l = limits_from_rate_limit("p", msg, 0).expect("converte");
                    assert!(l.windows.iter().all(|w| (0.0..=100.0).contains(&w.percent) && w.resets_at.is_some()));
                    n += 1;
                }
            }
        }
        assert!(n > 0, "as fixtures têm rate_limit_event");
    }

    #[test]
    fn live_snapshot_joins_cache_window() {
        let store = Store::memory().unwrap();
        // Snapshot do cache do CLI (frações de segundo no reset).
        let cache = Limits {
            account: "p".into(),
            fetched_ms: 1_794_180_000_000,
            other_identity: false,
            windows: vec![Window {
                kind: "five_hour".into(),
                label: "Sessão (5h)".into(),
                percent: 60.0,
                resets_at: Some("2026-11-09T04:10:00.973056+00:00".into()),
                severity: None,
                hours: 5.0,
            }],
            extra: None,
            breakdown: vec![],
        };
        limits::snapshot(&store, &cache).unwrap();
        // Evento ao vivo 1h depois, reset em segundos inteiros: entra no mesmo grupo.
        let live = limits::canonicalize(&store, limits_from_rate_limit("p", &fixture_event(), 1_794_183_600_000).unwrap());
        assert_eq!(live.windows[0].resets_at.as_deref(), Some("2026-11-09T04:10:00.973056+00:00"));
        assert!(limits::save_live(&store, None, &live).unwrap());
        // Repetição imediata com os mesmos %: não grava de novo.
        let again = Limits { fetched_ms: live.fetched_ms + 1000, ..live.clone() };
        assert!(!limits::save_live(&store, Some(&live), &again).unwrap());
        let w = &live.windows[0];
        let now = DateTime::from_timestamp_millis(1_794_183_600_000).unwrap();
        let p = limits::project(&store, "p", w, now, now).unwrap();
        // 60% -> 82% em 1h.
        assert!((p.recent_rate.unwrap() - 22.0).abs() < 1e-6, "{p:?}");
    }

    #[test]
    fn alert_text_format() {
        let w = Window {
            kind: "five_hour".into(),
            label: "x".into(),
            percent: 76.0,
            resets_at: Some(limits::unix_to_rfc3339(Local::now().timestamp() + 3600).unwrap()),
            severity: None,
            hours: 5.0,
        };
        let s = alert_text("Pessoal", &w, 75, Local::now());
        assert!(s.starts_with("Conta Pessoal: 5h em 75% (reset "), "{s}");
        assert!(alert_text("Trabalho", &w, 100, Local::now()).contains("atingiu o limite"));
    }

    fn sum(input: u64, output: u64, cost: f64) -> Sum {
        let tokens = Tokens { input, output, cache_read: 100, ..Default::default() };
        Sum { tokens, requests: 2, cost_usd: cost, new_tokens: tokens.new_tokens(), processed: tokens.processed() }
    }

    fn sample_report() -> Report {
        Report {
            series: vec![Bucket { label: "2026-11-01".into(), start: 1_793_502_000, sum: sum(10, 20, 0.5) }],
            by_project: vec![(r"C:\proj, com vírgula".into(), sum(1, 2, 0.25))],
            by_model: vec![("claude-opus-5-5".into(), sum(3, 4, 1.0))],
            by_session: vec![("s1".into(), sum(5, 6, 0.1))],
            tools: vec![("Bash".into(), 7), ("Read".into(), 3)],
            blocks: vec![aggregate::Block {
                account: "p".into(),
                start: 1_793_502_000,
                end: 1_793_520_000,
                first: 1_793_502_100,
                last: 1_793_505_000,
                sum: sum(1, 1, 0.0),
                active: true,
                burn_per_min: 12.5,
                projected_total: Some(999),
                anchored: true,
                source: "hit".into(),
            }],
            ..Default::default()
        }
    }

    #[test]
    fn export_csv_formats() {
        let r = sample_report();
        let (h, rows) = export_rows(&r, &HashMap::new(), ExportTable::Projects);
        let csv = render_export(&h, &rows, ExportFormat::Csv);
        let lines: Vec<&str> = csv.split("\r\n").collect();
        assert_eq!(
            lines[0],
            "project,input,output,thinking,cache_write_5m,cache_write_1h,cache_read,new_tokens,total,requests,cost_usd,cache_hit_ratio"
        );
        // Campo com vírgula vai entre aspas; tokens novos = 1 + 2, total processado = +100.
        assert!(lines[1].starts_with("\"C:\\proj, com vírgula\",1,2,0,0,0,100,3,103,2,0.25,"), "{}", lines[1]);
        assert_eq!(lines.len(), 3); // cabeçalho, 1 linha, vazio após o último CRLF

        let (h, rows) = export_rows(&r, &HashMap::new(), ExportTable::Tools);
        assert_eq!(render_export(&h, &rows, ExportFormat::Csv), "tool,calls\r\nBash,7\r\nRead,3\r\n");

        let (h, rows) = export_rows(&r, &HashMap::new(), ExportTable::Blocks);
        let csv = render_export(&h, &rows, ExportFormat::Csv);
        assert!(csv
            .lines()
            .next()
            .unwrap()
            .starts_with("account,start,end,first,last,active,burn_per_min,projected_total,anchored,window_source,input"));
        assert!(csv.lines().nth(1).unwrap().contains(",true,12.5,999,true,hit,"));

        let info = HashMap::from([(
            "s1".to_string(),
            SessionInfo { account: "p".into(), path: None, cwd: Some(r"C:\x".into()), title: "Diz \"oi\"".into(), updated: None },
        )]);
        let (h, rows) = export_rows(&r, &info, ExportTable::Sessions);
        let csv = render_export(&h, &rows, ExportFormat::Csv);
        assert!(csv.lines().nth(1).unwrap().starts_with("s1,p,\"Diz \"\"oi\"\"\",C:\\x,5,6,"), "{csv}");
    }

    #[test]
    fn export_json_formats() {
        let r = sample_report();
        let (h, rows) = export_rows(&r, &HashMap::new(), ExportTable::Series);
        let v: Value = serde_json::from_str(&render_export(&h, &rows, ExportFormat::Json)).unwrap();
        let row = &v.as_array().unwrap()[0];
        assert_eq!(row["bucket"], "2026-11-01");
        assert_eq!(row["input"], 10);
        assert_eq!(row["new_tokens"], 30, "entrada + saída, sem leitura de cache");
        assert_eq!(row["total"], 130, "total processado continua com o mesmo nome");
        assert_eq!(row["cost_usd"], 0.5);
        assert!(row["start"].as_str().unwrap().starts_with("2026-1"));
        let (h, rows) = export_rows(&r, &HashMap::new(), ExportTable::Blocks);
        let v: Value = serde_json::from_str(&render_export(&h, &rows, ExportFormat::Json)).unwrap();
        assert_eq!(v[0]["active"], true);
        assert_eq!(v[0]["projected_total"], 999);
        assert_eq!(v[0]["anchored"], true);
        assert_eq!(v[0]["window_source"], "hit");
        let (h, rows) = export_rows(&r, &HashMap::new(), ExportTable::Models);
        let v: Value = serde_json::from_str(&render_export(&h, &rows, ExportFormat::Json)).unwrap();
        assert_eq!(v[0]["model"], "claude-opus-5-5");
    }

    #[test]
    fn periods_and_series_fill() {
        let now = 1_800_000_000;
        assert_eq!(resolve_period(Some("24h"), None, None, now).unwrap(), (Some(now - 86400), None));
        assert_eq!(resolve_period(Some("all"), Some(1), Some(2), now).unwrap(), (None, None));
        assert_eq!(resolve_period(Some("custom"), Some(10), Some(20), now).unwrap(), (Some(10), Some(20)));
        assert!(resolve_period(Some("custom"), Some(20), Some(10), now).is_err());
        assert!(resolve_period(Some("2y"), None, None, now).is_err());

        let (_, d0) = aggregate::bucket_of(now - 5 * 86400, Granularity::Day);
        let series = vec![Bucket { label: "x".into(), start: d0 + 2 * 86400, sum: sum(1, 1, 0.0) }];
        let filled = fill_series(series, Some(d0), d0 + 4 * 86400 + 10, Granularity::Day);
        assert_eq!(filled.len(), 5);
        assert!(filled.windows(2).all(|w| w[1].start > w[0].start));
        assert_eq!(filled.iter().filter(|b| b.sum.requests > 0).count(), 1);
        let (_, m0) = aggregate::bucket_of(now - 200 * 86400, Granularity::Month);
        assert!((6..=8).contains(&fill_series(vec![], Some(m0), now, Granularity::Month).len()));
    }

    #[test]
    fn thresholds_validation() {
        assert_eq!(normalize_thresholds(&[90, 50, 75, 50]).unwrap(), vec![50, 75, 90]);
        assert!(normalize_thresholds(&[0]).is_err());
        assert!(normalize_thresholds(&[101]).is_err());
    }

    #[test]
    fn subagent_file_maps_to_main_session() {
        let p = main_session_file(r"C:\h\projects\c--p\abc\subagents\agent-1.jsonl");
        assert_eq!(p, PathBuf::from(r"C:\h\projects\c--p\abc.jsonl"));
        assert_eq!(main_session_file(r"C:\h\projects\c--p\abc.jsonl"), PathBuf::from(r"C:\h\projects\c--p\abc.jsonl"));
    }
}
