//! Limites do plano por conta. Três fontes, da mais fraca para a mais forte:
//!
//! 1. **cache do CLI** — `cachedUsageUtilization` no `.claude.json` da conta. É o que o CLI
//!    oficial grava, mas demora a aparecer (e na conta Trabalho desta máquina ainda não existe);
//! 2. **snapshots** — tudo que o Tandem já viu, gravado em `limit_snapshots`. Serve de
//!    histórico e de ritmo (%/h);
//! 3. **ao vivo** — `rate_limit_event` do próprio stream do CLI, com `utilization`,
//!    `resetsAt` e `unifiedWindows`. É a **única** fonte em tempo real.
//!
//! [`effective`] junta as três: o cache como base e qualquer snapshot mais novo por cima.
//! A CLI e o app usam a mesma função, então `tandem limits` não diz mais "sem dados" quando
//! existe medição ao vivo mais nova que o cache.
//!
//! As mensagens "You've hit your 5-hour limit — resets 11:10am" das transcrições são lidas
//! por [`parse_limit_hit`]: dão o **reset real** de janelas antigas, que é o que ancora os
//! blocos de 5h do histórico (ver [`window_anchors`]).

use crate::accounts::{identity_from_oauth, read_json};
use crate::config::Account;
use crate::store::Store;
use anyhow::Result;
use chrono::{DateTime, Datelike, Local, SecondsFormat, TimeZone, Utc};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Window {
    pub kind: String,
    pub label: String,
    pub percent: f64,
    pub resets_at: Option<String>,
    pub severity: Option<String>,
    /// Duração nominal da janela em horas (5 ou 168).
    pub hours: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Extra {
    pub enabled: bool,
    pub used: f64,
    pub limit: f64,
    pub percent: f64,
    pub currency: String,
    pub disabled_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Limits {
    pub account: String,
    pub fetched_ms: i64,
    /// O cache é de outra identidade (ex.: sobrou do antigo `/trabalho`/`/pessoal`).
    pub other_identity: bool,
    pub windows: Vec<Window>,
    pub extra: Option<Extra>,
    pub breakdown: Vec<(String, f64)>,
}

/// (tipo, rótulo, rótulo curto, horas da janela).
pub const KINDS: [(&str, &str, &str, f64); 7] = [
    ("five_hour", "Sessão (5h)", "5h", 5.0),
    ("seven_day", "Semanal (todos os modelos)", "semanal", 168.0),
    // A semanal contando também o uso extra (créditos), que a API passou a mandar à parte.
    ("seven_day_overage_included", "Semanal (com uso extra)", "semanal + extra", 168.0),
    ("seven_day_opus", "Semanal Opus", "semanal Opus", 168.0),
    ("seven_day_sonnet", "Semanal Sonnet", "semanal Sonnet", 168.0),
    ("seven_day_oauth_apps", "Semanal apps", "semanal apps", 168.0),
    ("seven_day_cowork", "Semanal Cowork", "semanal Cowork", 168.0),
];

/// Rótulo, rótulo curto e duração de um tipo de janela (tipos desconhecidos também funcionam).
pub fn kind_info(kind: &str) -> (String, String, f64) {
    match KINDS.iter().find(|k| k.0 == kind) {
        Some(k) => (k.1.into(), k.2.into(), k.3),
        None => {
            let (label, short) = humanize_kind(kind);
            (label, short, if kind.starts_with("five_hour") { 5.0 } else { 168.0 })
        }
    }
}

/// Rótulo legível para um tipo de janela que a tabela ainda não conhece.
///
/// A API acrescenta janelas sem aviso (`seven_day_overage_included` chegou assim), e mostrar o
/// identificador cru na tela é pior do que um rótulo aproximado: `seven_day_<resto>` vira
/// "Semanal (<resto>)", `five_hour_<resto>` vira "Sessão de 5h (<resto>)".
fn humanize_kind(kind: &str) -> (String, String) {
    let resto = |p: &str| kind.strip_prefix(p).map(|r| r.trim_start_matches('_').replace('_', " ")).filter(|r| !r.is_empty());
    if let Some(r) = resto("seven_day") {
        return (format!("Semanal ({r})"), format!("semanal {r}"));
    }
    if let Some(r) = resto("five_hour") {
        return (format!("Sessão de 5h ({r})"), format!("5h {r}"));
    }
    let t = kind.replace('_', " ");
    let mut c = t.chars();
    let label = c.next().map(|p| p.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default();
    (label, t)
}

/// Uma janela que passou do limite de consumo configurado ([`crate::config::Guard`]).
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Breach {
    pub kind: String,
    pub label: String,
    pub percent: f64,
    pub threshold: u8,
    pub resets_at: Option<String>,
}

/// A janela mais estourada em relação ao limite configurado, se houver.
///
/// Janela que já reiniciou depois da leitura não conta: o percentual dela é velho, e travar a
/// conta por um número que não vale mais seria pior do que não travar.
pub fn guard_breach(l: &Limits, g: &crate::config::Guard, now_s: i64) -> Option<Breach> {
    l.windows
        .iter()
        .filter(|w| w.resets_at.as_deref().and_then(|r| DateTime::parse_from_rfc3339(r).ok()).map_or(true, |r| r.timestamp() > now_s))
        .filter_map(|w| {
            let t = g.threshold(&w.kind)?;
            (w.percent >= f64::from(t)).then(|| Breach {
                kind: w.kind.clone(),
                label: w.label.clone(),
                percent: w.percent,
                threshold: t,
                resets_at: w.resets_at.clone(),
            })
        })
        .max_by(|a, b| (a.percent - f64::from(a.threshold)).total_cmp(&(b.percent - f64::from(b.threshold))))
}

/// Posição do tipo na ordem de exibição.
pub fn kind_order(kind: &str) -> usize {
    KINDS.iter().position(|k| k.0 == kind).unwrap_or(KINDS.len())
}

/// Diferença máxima (s) para considerar dois `resets_at` a mesma janela. O cache do CLI grava
/// frações de segundo que variam entre leituras, e o `rate_limit_event` vem em segundos inteiros.
pub const RESET_TOLERANCE_S: i64 = 120;
/// Snapshot ao vivo repetido (mesmos %) só é gravado de novo depois deste intervalo.
pub const LIVE_REPEAT_MS: i64 = 5 * 60 * 1000;

pub fn parse(account: &str, global: &Value) -> Option<Limits> {
    let c = global.get("cachedUsageUtilization")?;
    let u = c.get("utilization")?;
    let mine = identity_from_oauth(global).and_then(|i| i.account_uuid);
    let cached_for = c.get("accountUuid").and_then(Value::as_str);
    let severity_by_reset = |reset: Option<&str>| -> Option<String> {
        u.get("limits")?
            .as_array()?
            .iter()
            .find_map(|l| (l.get("resets_at").and_then(Value::as_str) == reset).then(|| l.get("severity")?.as_str().map(String::from)).flatten())
    };
    let mut windows = vec![];
    for (kind, label, _, hours) in KINDS {
        let Some(w) = u.get(kind).filter(|w| w.is_object()) else {
            continue;
        };
        let Some(pct) = w.get("utilization").and_then(Value::as_f64) else {
            continue;
        };
        let resets_at = w.get("resets_at").and_then(Value::as_str).map(String::from);
        windows.push(Window {
            kind: kind.into(),
            label: label.into(),
            percent: pct,
            severity: severity_by_reset(resets_at.as_deref()),
            resets_at,
            hours,
        });
    }
    let extra = u.get("extra_usage").filter(|e| e.is_object()).map(|e| {
        let dec = e.get("decimal_places").and_then(Value::as_i64).unwrap_or(2) as i32;
        let scale = 10f64.powi(dec);
        Extra {
            enabled: e.get("is_enabled").and_then(Value::as_bool).unwrap_or(false),
            used: e.get("used_credits").and_then(Value::as_f64).unwrap_or(0.0) / scale,
            limit: e.get("monthly_limit").and_then(Value::as_f64).unwrap_or(0.0) / scale,
            percent: e.get("utilization").and_then(Value::as_f64).unwrap_or(0.0),
            currency: e.get("currency").and_then(Value::as_str).unwrap_or("USD").into(),
            disabled_reason: e.get("disabled_reason").and_then(Value::as_str).map(String::from),
        }
    });
    let breakdown = u
        .get("seven_day_breakdown")
        .and_then(|b| b.get("rows"))
        .and_then(Value::as_array)
        .map(|rows| rows.iter().filter_map(|r| Some((r.get("display_name")?.as_str()?.to_string(), r.get("percent")?.as_f64()?))).collect())
        .unwrap_or_default();
    Some(Limits {
        account: account.into(),
        fetched_ms: c.get("fetchedAtMs").and_then(Value::as_i64).unwrap_or(0),
        other_identity: matches!((mine.as_deref(), cached_for), (Some(a), Some(b)) if a != b),
        windows,
        extra,
        breakdown,
    })
}

pub fn read(acc: &Account) -> Option<Limits> {
    parse(&acc.id, &read_json(&acc.global_json()).ok()?)
}

/// Grava os % atuais como snapshot (para histórico e cálculo de ritmo).
pub fn snapshot(store: &Store, l: &Limits) -> Result<()> {
    snapshot_as(store, l, LimitSource::Cache)
}

/// Grava o snapshot dizendo **de onde ele veio**.
///
/// A origem precisa ficar no banco porque, sem ela, [`effective`] não tinha como saber: ela
/// marcava como `live` todo snapshot mais novo que o cache do CLI. Enquanto o cache existia isso
/// coincidia com a verdade — só um `rate_limit_event` produz medição mais nova que ele. Mas o CLI
/// **apaga** o `cachedUsageUtilization` (visto no `.claude.json` da conta pessoal), e aí o
/// `fetched_ms` de referência vira 0: o snapshot que tinha sido lido do próprio cache de manhã
/// passava a ser "mais novo que o cache" e aparecia na barra de status com o ponto de **ao vivo**,
/// horas depois.
pub fn snapshot_as(store: &Store, l: &Limits, source: LimitSource) -> Result<()> {
    if l.other_identity || l.fetched_ms == 0 {
        return Ok(());
    }
    for w in &l.windows {
        store.conn.execute(
            "INSERT OR IGNORE INTO limit_snapshots(account, fetched_ms, kind, percent, resets_at, source) VALUES (?1,?2,?3,?4,?5,?6)",
            params![l.account, l.fetched_ms, w.kind, w.percent, w.resets_at, source.as_str()],
        )?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Fonte ao vivo (`rate_limit_event`)

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

/// `status` do `rate_limit_event` -> severity no formato do cache.
pub fn severity_of(status: Option<&str>) -> Option<String> {
    Some(
        match status? {
            "allowed" => "normal",
            "allowed_warning" => "warning",
            "rejected" => "critical",
            s => s,
        }
        .to_string(),
    )
}

/// Unix (s) -> RFC 3339 em UTC (`2026-11-09T04:10:00+00:00`).
pub fn unix_to_rfc3339(s: i64) -> Option<String> {
    DateTime::from_timestamp(s, 0).map(|d| d.to_rfc3339_opts(SecondsFormat::Secs, false))
}

/// Converte um `rate_limit_event` (a mensagem inteira ou só o `rate_limit_info`) em [`Limits`].
/// `utilization` vem de 0 a 1 e vira %; `resetsAt` vem em unix segundos e vira RFC 3339.
/// Usa `unifiedWindows` quando existe; senão, a janela do topo (`rateLimitType`).
pub fn limits_from_rate_limit(account: &str, raw: &Value, now_ms: i64) -> Option<Limits> {
    let info = raw.get("rate_limit_info").unwrap_or(raw);
    let mut windows: Vec<Window> = vec![];
    let mut push = |kind: &str, w: &Value| {
        let Some(u) = w.get("utilization").and_then(Value::as_f64) else { return };
        if windows.iter().any(|x| x.kind == kind) {
            return;
        }
        let reset = w.get("resetsAt").and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)));
        let (label, _, hours) = kind_info(kind);
        windows.push(Window {
            kind: kind.into(),
            label,
            percent: round2(u * 100.0),
            resets_at: reset.and_then(unix_to_rfc3339),
            severity: severity_of(w.get("status").and_then(Value::as_str)),
            hours,
        });
    };
    if let Some(map) = info.get("unifiedWindows").and_then(Value::as_object) {
        for (k, w) in map {
            push(k, w);
        }
    }
    if let Some(kind) = info.get("rateLimitType").and_then(Value::as_str) {
        push(kind, info);
    }
    if windows.is_empty() {
        return None;
    }
    windows.sort_by_key(|w| kind_order(&w.kind));
    Some(Limits { account: account.into(), fetched_ms: now_ms, other_identity: false, windows, extra: None, breakdown: vec![] })
}

/// Reaproveita o `resets_at` já gravado para a mesma janela (±2 min), para que snapshots do
/// cache e ao vivo caiam no mesmo grupo (o ritmo e os alertas agrupam por esse texto).
pub fn canonical_reset(store: &Store, account: &str, kind: &str, reset: &str) -> String {
    let Some(t) = crate::metrics::indexer::parse_ts(reset) else { return reset.into() };
    let Ok(mut st) = store.conn.prepare_cached(
        "SELECT resets_at FROM limit_snapshots WHERE account=?1 AND kind=?2 AND resets_at IS NOT NULL
         ORDER BY fetched_ms DESC LIMIT 50",
    ) else {
        return reset.into();
    };
    let Ok(rows) = st.query_map(params![account, kind], |r| r.get::<_, String>(0)) else { return reset.into() };
    for r in rows.flatten() {
        if r == reset || crate::metrics::indexer::parse_ts(&r).is_some_and(|x| (x - t).abs() <= RESET_TOLERANCE_S) {
            return r;
        }
    }
    reset.into()
}

pub fn canonicalize(store: &Store, mut l: Limits) -> Limits {
    for w in &mut l.windows {
        if let Some(r) = &w.resets_at {
            w.resets_at = Some(canonical_reset(store, &l.account, &w.kind, r));
        }
    }
    l
}

/// Grava o snapshot ao vivo, a não ser que seja repetição recente do anterior.
pub fn save_live(store: &Store, prev: Option<&Limits>, l: &Limits) -> Result<bool> {
    let same = prev.is_some_and(|p| {
        l.fetched_ms - p.fetched_ms < LIVE_REPEAT_MS
            && p.windows.len() == l.windows.len()
            && p.windows.iter().zip(&l.windows).all(|(a, b)| a.kind == b.kind && a.percent == b.percent && a.resets_at == b.resets_at)
    });
    if same {
        return Ok(false);
    }
    snapshot_as(store, l, LimitSource::Live)?;
    Ok(true)
}

/// De onde veio cada % mostrado.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LimitSource {
    /// `cachedUsageUtilization` do `.claude.json` — lido agora ou gravado antes como snapshot.
    Cache,
    /// Veio de um `rate_limit_event` de uma conversa (snapshot gravado com `source = 'live'`).
    Live,
}

impl LimitSource {
    pub fn label(self) -> &'static str {
        match self {
            LimitSource::Cache => "cache do CLI",
            LimitSource::Live => "ao vivo",
        }
    }

    /// Como fica gravado em `limit_snapshots.source`.
    pub fn as_str(self) -> &'static str {
        match self {
            LimitSource::Cache => "cache",
            LimitSource::Live => "live",
        }
    }

    /// Leitura da coluna. `NULL` (linha anterior à coluna) e valor desconhecido viram `Cache`:
    /// é o rótulo que não promete frescor nenhum, então errar para esse lado não engana ninguém.
    pub fn from_column(v: Option<&str>) -> Self {
        if v == Some("live") {
            LimitSource::Live
        } else {
            LimitSource::Cache
        }
    }
}

/// Limites efetivos de uma conta: o cache do `.claude.json` com os snapshots mais novos por
/// cima. Devolve os limites e, por janela, `(medido_em_ms, origem)`.
pub fn effective(store: &Store, acc: &Account, live: Option<&Limits>) -> Result<Option<(Limits, Vec<(i64, LimitSource)>)>> {
    let base = read(acc);
    let has_base = base.is_some();
    let mut l = base.unwrap_or_else(|| Limits {
        account: acc.id.clone(),
        fetched_ms: 0,
        other_identity: false,
        windows: vec![],
        extra: None,
        breakdown: vec![],
    });
    if l.other_identity {
        // O cache é de outra conta: só valem os snapshots (gravados só com dado desta conta).
        l.windows.clear();
        l.extra = None;
        l.breakdown.clear();
        l.fetched_ms = 0;
    }
    let mut l = canonicalize(store, l);
    let mut meta: Vec<(i64, LimitSource)> = l.windows.iter().map(|_| (l.fetched_ms, LimitSource::Cache)).collect();
    // Com `MAX()`, o SQLite garante que as colunas soltas (`percent`, `resets_at`, `source`) vêm
    // da MESMA linha do máximo — é o que faz o snapshot mais novo de cada tipo vir inteiro.
    let mut st =
        store.conn.prepare_cached("SELECT kind, percent, resets_at, MAX(fetched_ms), source FROM limit_snapshots WHERE account=?1 GROUP BY kind")?;
    let rows: Vec<(String, f64, Option<String>, i64, Option<String>)> =
        st.query_map(params![acc.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?.collect::<rusqlite::Result<_>>()?;
    for (kind, pct, reset, ms, source) in rows {
        if ms <= l.fetched_ms {
            continue;
        }
        // A origem é a que foi GRAVADA com o snapshot, não "é mais novo que o cache, logo é ao
        // vivo" — essa dedução quebrava quando o CLI apagava o cache (ver `snapshot_as`).
        let source = LimitSource::from_column(source.as_deref());
        let sev = live.and_then(|x| x.windows.iter().find(|w| w.kind == kind && w.resets_at == reset)).and_then(|w| w.severity.clone());
        match l.windows.iter().position(|w| w.kind == kind) {
            Some(i) => {
                let w = &mut l.windows[i];
                if w.resets_at != reset || sev.is_some() {
                    w.severity = sev;
                }
                w.percent = pct;
                w.resets_at = reset;
                meta[i] = (ms, source);
            }
            None => {
                let (label, _, hours) = kind_info(&kind);
                l.windows.push(Window { kind, label, percent: pct, resets_at: reset, severity: sev, hours });
                meta.push((ms, source));
            }
        }
    }
    if l.other_identity && !l.windows.is_empty() {
        l.other_identity = false;
    }
    if !has_base && l.windows.is_empty() {
        return Ok(None);
    }
    let mut zipped: Vec<_> = l.windows.drain(..).zip(meta).collect();
    zipped.sort_by_key(|(w, _)| kind_order(&w.kind));
    let (windows, meta): (Vec<_>, Vec<_>) = zipped.into_iter().unzip();
    l.windows = windows;
    Ok(Some((l, meta)))
}

// ---------------------------------------------------------------------------
// Âncoras: janelas reais que a API informou

/// Janela real de 5h (ou semanal) informada pela API: termina em `resets_at`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Anchor {
    /// Conta do Tandem (resolvida) a que a janela pertence.
    pub account: String,
    pub kind: String,
    /// Fim da janela, em unix segundos — é o `resets_at` que a API informou.
    pub resets_at: i64,
    /// `snapshot` (cache/ao vivo) ou `hit` (mensagem de limite atingido na transcrição).
    pub from: String,
}

/// Todas as janelas reais conhecidas de um tipo (`five_hour`, `seven_day`...).
/// Vem de duas fontes: `limit_snapshots` (cache do CLI e `rate_limit_event`) e `limit_hits`
/// (mensagens "hit your … limit" das transcrições, que cobrem o histórico).
pub fn window_anchors(store: &Store, kind: &str, resolve: &dyn Fn(&str, &str, &str) -> String) -> Result<Vec<Anchor>> {
    let mut out: Vec<Anchor> = vec![];
    let mut st = store.conn.prepare("SELECT DISTINCT account, resets_at FROM limit_snapshots WHERE kind=?1 AND resets_at IS NOT NULL")?;
    for row in st.query_map(params![kind], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (account, reset) = row?;
        if let Some(ts) = crate::metrics::indexer::parse_ts(&reset) {
            out.push(Anchor { account, kind: kind.into(), resets_at: ts, from: "snapshot".into() });
        }
    }
    let mut st = store.conn.prepare("SELECT own_acct, own_org, account, resets_at FROM limit_hits WHERE kind=?1")?;
    for row in st.query_map(params![kind], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?)))? {
        let (acct, org, folder, resets_at) = row?;
        out.push(Anchor { account: resolve(&acct, &org, &folder), kind: kind.into(), resets_at, from: "hit".into() });
    }
    out.sort_by(|a, b| (a.account.as_str(), a.resets_at).cmp(&(b.account.as_str(), b.resets_at)));
    out.dedup_by(|a, b| a.account == b.account && (a.resets_at - b.resets_at).abs() <= RESET_TOLERANCE_S);
    Ok(out)
}

/// Lê "You've hit your 5-hour limit — resets 11:10am (America/Sao_Paulo)" e devolve
/// `(tipo da janela, reset em unix segundos)`.
///
/// A mensagem traz só o horário (e, na semanal, o dia), no fuso do usuário. O instante é
/// reconstruído no **fuso local da máquina** escolhendo o candidato que cai depois da
/// mensagem e dentro da duração da janela — é o único que faz sentido. Se a máquina estiver
/// num fuso diferente do da mensagem, o resultado sai deslocado; por isso a âncora do cache
/// e do `rate_limit_event` (que vêm em unix) tem prioridade.
pub fn parse_limit_hit(text: &str, ts: i64) -> Option<(String, i64)> {
    if !text.contains("hit your") {
        return None;
    }
    let kind = if text.contains("5-hour") || text.contains("session limit") {
        "five_hour"
    } else if text.contains("weekly") {
        "seven_day"
    } else {
        return None; // "monthly spend limit" não tem janela de tokens
    };
    let after = text.split("resets ").nth(1)?;
    let spec = after.split(" (").next()?.trim().trim_end_matches('.');
    let max_ahead = if kind == "five_hour" { 5 * 3600 + 600 } else { 8 * 86400 };
    let reset = resolve_reset(spec, ts, max_ahead)?;
    Some((kind.into(), reset))
}

const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];

/// "11:10am" ou "Nov 11, 7pm" -> unix, escolhendo o candidato logo depois de `ts`.
fn resolve_reset(spec: &str, ts: i64, max_ahead: i64) -> Option<i64> {
    let (date, clock) = match spec.split_once(", ") {
        Some((d, c)) => (Some(d), c),
        None => (None, spec),
    };
    let (h, m) = parse_clock(clock)?;
    let base = Local.timestamp_opt(ts, 0).single()?;
    let mut best: Option<i64> = None;
    let mut consider = |y: i32, mo: u32, d: u32| {
        if let Some(c) = Local.with_ymd_and_hms(y, mo, d, h, m, 0).earliest() {
            let c = c.timestamp();
            if c > ts && c - ts <= max_ahead && best.map_or(true, |b| c < b) {
                best = Some(c);
            }
        }
    };
    match date {
        Some(d) => {
            let (mon, day) = parse_month_day(d)?;
            for y in [base.year(), base.year() + 1] {
                consider(y, mon, day);
            }
        }
        None => {
            // Mesmo dia ou o seguinte (uma janela de 5h nunca passa de um dia).
            for off in 0..=1 {
                let day = base + chrono::Duration::days(off);
                consider(day.year(), day.month(), day.day());
            }
        }
    }
    best
}

/// "11:10am", "7pm", "13:40".
fn parse_clock(s: &str) -> Option<(u32, u32)> {
    let low = s.trim().to_lowercase();
    let (body, pm, has_ampm) = match (low.strip_suffix("am"), low.strip_suffix("pm")) {
        (Some(b), _) => (b.trim().to_string(), false, true),
        (_, Some(b)) => (b.trim().to_string(), true, true),
        _ => (low, false, false),
    };
    let (hs, ms) = body.split_once(':').unwrap_or((body.as_str(), "0"));
    let mut h: u32 = hs.trim().parse().ok()?;
    let m: u32 = ms.trim().parse().ok()?;
    if has_ampm {
        if h == 12 {
            h = 0;
        }
        if pm {
            h += 12;
        }
    }
    (h < 24 && m < 60).then_some((h, m))
}

/// "Nov 11" -> (11, 11).
fn parse_month_day(s: &str) -> Option<(u32, u32)> {
    let (mon, day) = s.trim().split_once(' ')?;
    let mon = mon.to_lowercase();
    let i = MONTHS.iter().position(|m| mon.starts_with(m))? as u32 + 1;
    Some((i, day.trim().parse().ok()?))
}

// ---------------------------------------------------------------------------
// Projeção e alertas

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Projection {
    /// %/hora desde o início da janela (supõe uso desde o começo).
    pub avg_rate: Option<f64>,
    /// %/hora entre os snapshots desta janela (mais fiel ao ritmo atual).
    pub recent_rate: Option<f64>,
    /// Quando chega a 100% no ritmo usado (recente se houver, senão médio).
    pub hits_100_at: Option<DateTime<Utc>>,
    pub hits_before_reset: bool,
    pub hours_to_reset: Option<f64>,
    /// A janela já reiniciou depois da leitura do cache: o % real agora é desconhecido (≈0).
    pub expired: bool,
}

/// `measured_at` = quando o % foi medido (`fetchedAtMs`). O ritmo é calculado a partir dali.
pub fn project(store: &Store, account: &str, w: &Window, now: DateTime<Utc>, measured_at: DateTime<Utc>) -> Result<Projection> {
    let reset = w.resets_at.as_deref().and_then(|r| DateTime::parse_from_rfc3339(r).ok()).map(|d| d.with_timezone(&Utc));
    let hours_to_reset = reset.map(|r| (r - now).num_seconds() as f64 / 3600.0);
    let expired = reset.is_some_and(|r| r <= now);
    let avg_rate = reset.and_then(|r| {
        let elapsed = w.hours - (r - measured_at).num_seconds() as f64 / 3600.0;
        (elapsed > 0.05).then(|| w.percent / elapsed)
    });
    let mut stmt =
        store.conn.prepare("SELECT fetched_ms, percent FROM limit_snapshots WHERE account=?1 AND kind=?2 AND resets_at IS ?3 ORDER BY fetched_ms")?;
    let pts: Vec<(i64, f64)> = stmt.query_map(params![account, w.kind, w.resets_at], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<Result<_, _>>()?;
    let recent_rate = match (pts.first(), pts.last()) {
        (Some(a), Some(b)) if b.0 - a.0 >= 10 * 60 * 1000 => Some((b.1 - a.1) / ((b.0 - a.0) as f64 / 3_600_000.0)),
        _ => None,
    };
    let rate = recent_rate.or(avg_rate).filter(|r| *r > 0.0 && !expired);
    let hits_100_at = rate.map(|r| measured_at + chrono::Duration::seconds((((100.0 - w.percent).max(0.0) / r) * 3600.0) as i64));
    let hits_before_reset = matches!((hits_100_at, reset), (Some(h), Some(r)) if h < r);
    Ok(Projection { avg_rate, recent_rate, hits_100_at, hits_before_reset, hours_to_reset, expired })
}

/// Limiares cruzados agora que ainda não geraram alerta nesta janela.
pub fn new_alerts(store: &Store, l: &Limits, thresholds: &[u8]) -> Result<Vec<(Window, u8)>> {
    let mut out = vec![];
    if l.other_identity {
        return Ok(out);
    }
    for w in &l.windows {
        let reset = w.resets_at.clone().unwrap_or_default();
        if let Some(t) = thresholds.iter().copied().filter(|t| w.percent >= *t as f64).max() {
            if store.mark_alert(&l.account, &w.kind, &reset, t)? {
                out.push((w.clone(), t));
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// O limite de consumo só dispara com o recurso ligado, na janela configurada, em janela
    /// que ainda vale, e a partir do percentual escolhido.
    #[test]
    fn guard_breach_rules() {
        use crate::config::Guard;
        let w = |kind: &str, pct: f64, reset: &str| Window {
            kind: kind.into(),
            label: kind.into(),
            percent: pct,
            resets_at: Some(reset.into()),
            severity: None,
            hours: 5.0,
        };
        let agora = DateTime::parse_from_rfc3339("2026-11-15T12:00:00Z").unwrap().timestamp();
        let futuro = "2026-11-15T15:00:00Z";
        let passado = "2026-11-15T11:00:00Z";
        let l = |ws: Vec<Window>| Limits { account: "a".into(), fetched_ms: 0, other_identity: false, windows: ws, extra: None, breakdown: vec![] };
        let g = Guard { enabled: true, five_hour: Some(80), seven_day: Some(90) };

        // Abaixo do teto: nada.
        assert!(guard_breach(&l(vec![w("five_hour", 79.9, futuro)]), &g, agora).is_none());
        // No teto ou acima: dispara.
        let b = guard_breach(&l(vec![w("five_hour", 80.0, futuro)]), &g, agora).unwrap();
        assert_eq!((b.kind.as_str(), b.threshold), ("five_hour", 80));
        // Desligado: nunca dispara.
        assert!(guard_breach(&l(vec![w("five_hour", 99.0, futuro)]), &Guard { enabled: false, ..g.clone() }, agora).is_none());
        // Janela sem teto configurado não conta.
        assert!(guard_breach(&l(vec![w("seven_day", 99.0, futuro)]), &Guard { seven_day: None, ..g.clone() }, agora).is_none());
        // Janela que já reiniciou: o percentual é velho.
        assert!(guard_breach(&l(vec![w("five_hour", 99.0, passado)]), &g, agora).is_none());
        // Duas estouradas: vence a que passou mais do próprio teto.
        let b = guard_breach(&l(vec![w("five_hour", 85.0, futuro), w("seven_day", 99.0, futuro)]), &g, agora).unwrap();
        assert_eq!(b.kind, "seven_day");
        // Teto fora de 1..=100 é ignorado (config escrita à mão).
        assert!(guard_breach(&l(vec![w("five_hour", 50.0, futuro)]), &Guard { enabled: true, five_hour: Some(0), seven_day: None }, agora).is_none());
    }

    /// Tipo de janela que a tabela não conhece nunca aparece cru na tela.
    #[test]
    fn unknown_window_kinds_get_a_readable_label() {
        assert_eq!(kind_info("seven_day_overage_included").0, "Semanal (com uso extra)");
        assert_eq!(kind_info("seven_day_haiku").0, "Semanal (haiku)");
        assert_eq!(kind_info("five_hour_extra").0, "Sessão de 5h (extra)");
        assert_eq!(kind_info("five_hour_extra").2, 5.0);
        assert_eq!(kind_info("monthly_cap").0, "Monthly cap");
        assert!(!kind_info("seven_day_xyz_abc").0.contains('_'));
    }
    use serde_json::json;

    fn sample(pct5: f64, fetched: i64) -> Value {
        json!({
            "oauthAccount": {"accountUuid": "acc-1"},
            "cachedUsageUtilization": {
                "fetchedAtMs": fetched, "accountUuid": "acc-1",
                "utilization": {
                    "five_hour": {"utilization": pct5, "resets_at": "2026-11-09T04:10:00+00:00"},
                    "seven_day": {"utilization": 87, "resets_at": "2026-11-11T22:00:00+00:00"},
                    "seven_day_opus": null,
                    "extra_usage": {"is_enabled": false, "monthly_limit": 15000, "used_credits": 0, "utilization": 0, "currency": "BRL", "decimal_places": 2, "disabled_reason": "out_of_credits"},
                    "limits": [{"kind": "weekly_all", "percent": 87, "severity": "warning", "resets_at": "2026-11-11T22:00:00+00:00"}],
                    "seven_day_breakdown": {"rows": [{"display_name": "Claude Code", "percent": 100}]}
                }
            }
        })
    }

    #[test]
    fn parses_and_projects() {
        let l = parse("p", &sample(20.0, 1_000_000)).unwrap();
        assert!(!l.other_identity);
        assert_eq!(l.windows.len(), 2);
        assert_eq!(l.windows[1].severity.as_deref(), Some("warning"));
        let e = l.extra.as_ref().unwrap();
        assert_eq!((e.limit, e.currency.as_str()), (150.0, "BRL"));
        assert_eq!(l.breakdown, vec![("Claude Code".to_string(), 100.0)]);

        let store = Store::memory().unwrap();
        snapshot(&store, &l).unwrap();
        snapshot(&store, &parse("p", &sample(40.0, 1_000_000 + 3_600_000)).unwrap()).unwrap();
        let now = DateTime::parse_from_rfc3339("2026-11-09T03:10:00+00:00").unwrap().with_timezone(&Utc);
        let w = &parse("p", &sample(40.0, 0)).unwrap().windows[0];
        let pr = project(&store, "p", w, now, now).unwrap();
        assert!(!pr.expired);
        assert!((pr.recent_rate.unwrap() - 20.0).abs() < 1e-9);
        assert!((pr.avg_rate.unwrap() - 10.0).abs() < 1e-9);
        assert!(!pr.hits_before_reset);

        let alerts = new_alerts(&store, &parse("p", &sample(80.0, 5)).unwrap(), &[50, 75, 90]).unwrap();
        assert_eq!(alerts.iter().map(|a| a.1).collect::<Vec<_>>(), vec![75, 75]);
        assert!(new_alerts(&store, &parse("p", &sample(80.0, 6)).unwrap(), &[50, 75, 90]).unwrap().is_empty());
    }

    /// Conta numa pasta temporária. `config_dir` fora de `~/.claude` faz o `.claude.json` ser
    /// lido de DENTRO da pasta temporária — o teste nunca encosta no `~/.claude.json` real.
    fn temp_account(dir: &std::path::Path) -> Account {
        Account { id: "p".into(), name: "P".into(), config_dir: dir.to_string_lossy().into_owned(), color: "#000".into(), default_model: None }
    }

    /// O bug de "sem dados de limite", na parte do backend: o CLI apagou o
    /// `cachedUsageUtilization` do `.claude.json`. O dado ainda existe (nos snapshots), mas tem
    /// que continuar dizendo que veio do CACHE — antes ele virava "ao vivo" e a barra de status
    /// acendia o ponto verde num número de horas atrás.
    #[test]
    fn snapshot_keeps_its_origin_when_the_cli_drops_the_cache() {
        let tmp = tempfile::tempdir().unwrap();
        let acc = temp_account(tmp.path());
        assert!(!acc.is_default_location(), "o teste não pode ler o .claude.json real");
        let file = acc.global_json();
        let store = Store::memory().unwrap();

        // 1. De manhã: o cache existe (20% na 5h) e o app grava o snapshot dele.
        std::fs::write(&file, sample(20.0, 1_000_000).to_string()).unwrap();
        let cache = read(&acc).unwrap();
        snapshot(&store, &cache).unwrap();
        let (_, meta) = effective(&store, &acc, None).unwrap().unwrap();
        assert!(meta.iter().all(|(_, s)| *s == LimitSource::Cache), "com o cache presente, tudo é cache");

        // 2. O CLI regrava o `.claude.json` SEM o `cachedUsageUtilization`.
        std::fs::write(&file, json!({"oauthAccount": {"accountUuid": "acc-1"}}).to_string()).unwrap();
        assert!(read(&acc).is_none(), "o cache sumiu");
        let (l, meta) = effective(&store, &acc, None).unwrap().expect("o dado tem que continuar existindo pelos snapshots");
        assert_eq!(l.windows.len(), 2, "5h e semanal continuam disponíveis");
        assert!(
            meta.iter().all(|(_, s)| *s == LimitSource::Cache),
            "um snapshot que veio do cache não pode virar 'ao vivo' só porque o cache sumiu: {meta:?}"
        );

        // 3. Chega um `rate_limit_event`: só a janela que ele trouxe vira ao vivo.
        let mut live = cache.clone();
        live.fetched_ms = 2_000_000;
        live.windows.retain(|w| w.kind == "five_hour");
        live.windows[0].percent = 41.0;
        assert!(save_live(&store, None, &live).unwrap());
        let (l, meta) = effective(&store, &acc, None).unwrap().unwrap();
        let por_tipo: Vec<(&str, f64, LimitSource)> = l.windows.iter().zip(&meta).map(|(w, (_, s))| (w.kind.as_str(), w.percent, *s)).collect();
        assert_eq!(
            por_tipo,
            vec![("five_hour", 41.0, LimitSource::Live), ("seven_day", 87.0, LimitSource::Cache)],
            "a 5h é a medição ao vivo nova; a semanal ainda é o snapshot do cache"
        );
    }

    /// Banco criado antes da coluna `source`: abre sem erro, ganha a coluna, e as linhas
    /// antigas (`NULL`) são lidas como cache — o rótulo que não promete frescor.
    #[test]
    fn old_snapshot_table_gets_the_source_column() {
        let tmp = tempfile::tempdir().unwrap();
        let db = tmp.path().join("state.db");
        {
            let c = rusqlite::Connection::open(&db).unwrap();
            c.execute_batch(
                "CREATE TABLE limit_snapshots (account TEXT NOT NULL, fetched_ms INTEGER NOT NULL, kind TEXT NOT NULL,
                 percent REAL NOT NULL, resets_at TEXT, PRIMARY KEY (account, fetched_ms, kind));
                 INSERT INTO limit_snapshots VALUES ('p', 5, 'five_hour', 33, NULL);",
            )
            .unwrap();
        }
        let store = Store::open(&db).unwrap();
        let src: Option<String> = store.conn.query_row("SELECT source FROM limit_snapshots", [], |r| r.get(0)).unwrap();
        assert_eq!(src, None, "linha antiga continua lá, sem origem");
        assert_eq!(LimitSource::from_column(src.as_deref()), LimitSource::Cache);
        // Abrir de novo não tenta acrescentar a coluna duas vezes.
        drop(store);
        Store::open(&db).unwrap();
    }

    #[test]
    fn detects_foreign_cache() {
        let mut v = sample(1.0, 1);
        v["oauthAccount"]["accountUuid"] = json!("acc-2");
        assert!(parse("p", &v).unwrap().other_identity);
    }

    #[test]
    fn limit_hit_messages() {
        // 2026-11-09 00:57 local: o reset de 1:10am é no mesmo dia, 13 min depois.
        let ts = Local.with_ymd_and_hms(2026, 11, 9, 0, 57, 47).unwrap().timestamp();
        let (kind, reset) = parse_limit_hit("You've hit your 5-hour limit \u{2014} resets 1:10am (America/Sao_Paulo)", ts).unwrap();
        assert_eq!(kind, "five_hour");
        assert_eq!(reset, Local.with_ymd_and_hms(2026, 11, 9, 1, 10, 0).unwrap().timestamp());

        // 23:30 local e reset 2:10am: cai no dia seguinte.
        let ts = Local.with_ymd_and_hms(2026, 11, 9, 23, 30, 0).unwrap().timestamp();
        let (_, reset) = parse_limit_hit("You've hit your session limit \u{2014} resets 2:10am (America/Sao_Paulo)", ts).unwrap();
        assert_eq!(reset, Local.with_ymd_and_hms(2026, 11, 10, 2, 10, 0).unwrap().timestamp());

        // Semanal, com data.
        let ts = Local.with_ymd_and_hms(2026, 11, 9, 9, 20, 0).unwrap().timestamp();
        let (kind, reset) = parse_limit_hit("You've hit your weekly limit \u{2014} resets Nov 11, 7pm (America/Sao_Paulo)", ts).unwrap();
        assert_eq!(kind, "seven_day");
        assert_eq!(reset, Local.with_ymd_and_hms(2026, 11, 11, 19, 0, 0).unwrap().timestamp());

        // Virada de ano: "Jan 2" visto em 31/12.
        let ts = Local.with_ymd_and_hms(2026, 12, 31, 20, 0, 0).unwrap().timestamp();
        let (_, reset) = parse_limit_hit("You've hit your weekly limit \u{2014} resets Jan 2, 7pm", ts).unwrap();
        assert_eq!(reset, Local.with_ymd_and_hms(2027, 1, 2, 19, 0, 0).unwrap().timestamp());

        // Gasto mensal não é janela de tokens; texto qualquer também não.
        assert!(parse_limit_hit("You've hit your monthly spend limit \u{2014} raise it at claude.ai", ts).is_none());
        assert!(parse_limit_hit("tudo certo por aqui", ts).is_none());
    }

    #[test]
    fn anchors_merge_snapshot_and_hit() {
        let store = Store::memory().unwrap();
        store
            .conn
            .execute(
                "INSERT INTO limit_snapshots(account,fetched_ms,kind,percent,resets_at) VALUES ('pessoal',1,'five_hour',50,'2026-11-09T04:10:00+00:00')",
                [],
            )
            .unwrap();
        let reset = crate::metrics::indexer::parse_ts("2026-11-09T04:10:00+00:00").unwrap();
        // Mesma janela vista pela transcrição (±1 min): não duplica.
        store
            .conn
            .execute(
                "INSERT INTO limit_hits(kind,resets_at,own_acct,own_org,account,ts) VALUES ('five_hour',?1,'acc-p','org-p','trabalho',1)",
                params![reset + 30],
            )
            .unwrap();
        // Outra janela, de outra identidade.
        store
            .conn
            .execute(
                "INSERT INTO limit_hits(kind,resets_at,own_acct,own_org,account,ts) VALUES ('five_hour',?1,'','org-trabalho','pessoal',1)",
                params![reset + 5 * 3600],
            )
            .unwrap();
        let resolve = |acct: &str, org: &str, folder: &str| -> String {
            match (acct, org) {
                ("acc-p", _) | (_, "org-p") => "pessoal".into(),
                (_, "org-trabalho") => "trabalho".into(),
                _ => folder.into(),
            }
        };
        let a = window_anchors(&store, "five_hour", &resolve).unwrap();
        assert_eq!(a.len(), 2, "{a:?}");
        assert!(a.iter().any(|x| x.account == "pessoal" && x.resets_at == reset));
        assert!(a.iter().any(|x| x.account == "trabalho" && x.resets_at == reset + 5 * 3600));
    }
}
