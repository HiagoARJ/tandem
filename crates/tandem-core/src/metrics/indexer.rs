//! Indexação incremental dos `.jsonl` (inclusive subagentes).
//!
//! O que entra no banco, por arquivo:
//! - **eventos de uso** (`usage_events`): uma linha por chamada à API, com o **dono real**
//!   resolvido por [`crate::metrics::attribution`] e deduplicada por conversa — a mesma
//!   `sessionId` copiada em duas pastas de conta vira **uma** linha;
//! - **ferramentas** (`tool_uses`);
//! - **totais oficiais** (`session_costs`), da linha `cost-state` que o próprio CLI grava;
//! - **âncoras de limite** (`limit_hits`), das mensagens "You've hit your 5-hour limit —
//!   resets …", que dão o reset real da janela.
//!
//! ## Leitura
//! Incremental por offset: só o que foi acrescentado desde a última passada é lido, e o
//! estado de atribuição em vigor no offset vai gravado junto (`files.own_*`).
//!
//! ## Paralelismo
//! Os arquivos são **lidos e parseados em paralelo** (rayon) em lotes; a gravação é feita
//! por quem chamou, em uma transação por lote. É mais rápido que uma conexão por thread
//! porque o SQLite serializa escritas de qualquer forma (WAL), e evita `SQLITE_BUSY`.

use super::attribution::{dedup_key, OwnerState, OwnerTracker, Via};
use super::limits::parse_limit_hit;
use super::{Tokens, UsageEvent};
use crate::config::Account;
use crate::sessions::{mtime_secs, top_fields};
use crate::store::{FileState, Store};
use anyhow::Result;
use rayon::prelude::*;
use rusqlite::params;
use serde_json::Value;
use std::io::{BufRead, BufReader, Seek, SeekFrom};
use std::path::{Path, PathBuf};

/// Arquivos lidos e parseados de uma vez antes de gravar. Lote maior = menos transações;
/// lote menor = progresso mais fino e menos memória.
const CHUNK: usize = 32;

#[derive(Debug, Default, Clone, Copy)]
pub struct IndexStats {
    pub files_seen: usize,
    pub files_read: usize,
    pub bytes_read: u64,
    /// Eventos gravados (inclui os que substituíram uma cópia já existente).
    pub events: usize,
    pub tool_uses: usize,
    /// Linhas `cost-state` aproveitadas.
    pub costs: usize,
    /// Âncoras de limite ("hit your … limit") encontradas.
    pub limit_hits: usize,
    pub millis: u64,
}

impl IndexStats {
    fn merge(&mut self, o: IndexStats) {
        self.files_seen += o.files_seen;
        self.files_read += o.files_read;
        self.bytes_read += o.bytes_read;
        self.events += o.events;
        self.tool_uses += o.tool_uses;
        self.costs += o.costs;
        self.limit_hits += o.limit_hits;
        self.millis += o.millis;
    }
}

/// Andamento da indexação (para a interface não ficar "parada").
#[derive(Debug, Clone)]
pub struct Progress {
    pub account: String,
    pub files_done: usize,
    pub files_total: usize,
    pub bytes_read: u64,
}

/// Todos os `.jsonl` sob `projects/` (recursivo: inclui `<sessão>/subagents/*.jsonl`).
pub fn all_jsonl(acc: &Account) -> Vec<PathBuf> {
    let mut out = vec![];
    let mut stack = vec![acc.projects_dir()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let p = e.path();
            match e.file_type() {
                Ok(t) if t.is_dir() => stack.push(p),
                Ok(t) if t.is_file() && p.extension().is_some_and(|x| x == "jsonl") => out.push(p),
                _ => {}
            }
        }
    }
    out
}

fn u(v: &Value, path: &[&str]) -> u64 {
    let mut cur = v;
    for k in path {
        match cur.get(k) {
            Some(x) => cur = x,
            None => return 0,
        }
    }
    cur.as_u64().unwrap_or(0)
}

pub fn parse_ts(s: &str) -> Option<i64> {
    chrono::DateTime::parse_from_rfc3339(s).ok().map(|d| d.timestamp())
}

/// Tokens de um objeto `usage` da API.
fn tokens_of(usage: &Value) -> Tokens {
    let creation_total = u(usage, &["cache_creation_input_tokens"]);
    let (w5, w1) = if usage.get("cache_creation").is_some() {
        (u(usage, &["cache_creation", "ephemeral_5m_input_tokens"]), u(usage, &["cache_creation", "ephemeral_1h_input_tokens"]))
    } else {
        (creation_total, 0)
    };
    Tokens {
        input: u(usage, &["input_tokens"]),
        output: u(usage, &["output_tokens"]),
        thinking: u(usage, &["output_tokens_details", "thinking_tokens"]),
        cache_write_5m: w5,
        cache_write_1h: w1,
        cache_read: u(usage, &["cache_read_input_tokens"]),
    }
}

/// Dados de um evento, sem a parte de "de quem é" (que vem do [`OwnerTracker`]).
#[derive(Debug, Clone, PartialEq)]
pub struct RawEvent {
    /// `<id da mensagem>:<requestId>` (ou o `uuid`, se faltarem os dois).
    pub key: String,
    pub session: Option<String>,
    pub cwd: Option<String>,
    pub model: Option<String>,
    pub ts: i64,
    pub tokens: Tokens,
    pub web_search: u64,
    pub web_fetch: u64,
    pub sidechain: bool,
    /// `(id, nome)` das ferramentas chamadas nesta mensagem.
    pub tools: Vec<(String, String)>,
}

/// Extrai um evento de uso de uma linha `assistant`. `None` se não tiver `usage` utilizável.
pub fn parse_event(v: &Value) -> Option<RawEvent> {
    let msg = v.get("message")?;
    let usage = msg.get("usage")?;
    let model = msg.get("model").and_then(Value::as_str).map(String::from);
    if model.as_deref() == Some("<synthetic>") {
        return None;
    }
    let ts = parse_ts(v.get("timestamp")?.as_str()?)?;
    let msg_id = msg.get("id").and_then(Value::as_str).unwrap_or("");
    let req_id = v.get("requestId").and_then(Value::as_str).unwrap_or("");
    let key = if msg_id.is_empty() && req_id.is_empty() { v.get("uuid").and_then(Value::as_str)?.to_string() } else { format!("{msg_id}:{req_id}") };
    let tools = msg
        .get("content")
        .and_then(Value::as_array)
        .map(|blocks| {
            blocks
                .iter()
                .filter(|b| b.get("type").and_then(Value::as_str) == Some("tool_use"))
                .filter_map(|b| Some((b.get("id")?.as_str()?.to_string(), b.get("name")?.as_str()?.to_string())))
                .collect()
        })
        .unwrap_or_default();
    Some(RawEvent {
        key,
        session: v.get("sessionId").and_then(Value::as_str).map(String::from),
        cwd: v.get("cwd").and_then(Value::as_str).map(String::from),
        model,
        ts,
        tokens: tokens_of(usage),
        web_search: u(usage, &["server_tool_use", "web_search_requests"]),
        web_fetch: u(usage, &["server_tool_use", "web_fetch_requests"]),
        sidechain: v.get("isSidechain").and_then(Value::as_bool).unwrap_or(false),
        tools,
    })
}

/// Totais oficiais de um modelo, como o CLI grava em `cost-state`/`modelUsage`.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ModelCost {
    pub model: String,
    pub tokens: Tokens,
    pub web_search: u64,
    pub cost_usd: f64,
}

/// Linha `cost-state`: os totais da conversa segundo o próprio CLI.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CostState {
    pub session: String,
    pub total_usd: f64,
    pub models: Vec<ModelCost>,
}

/// `{"type":"cost-state","sessionId":…,"totalCostUSD":…,"modelUsage":{…}}`.
pub fn parse_cost_state(v: &Value) -> Option<CostState> {
    let session = v.get("sessionId")?.as_str()?.to_string();
    let models = v
        .get("modelUsage")
        .and_then(Value::as_object)
        .map(|m| {
            m.iter()
                .map(|(model, x)| {
                    // O `cost-state` usa nomes em camelCase e separa a criação de cache em 5m/1h.
                    let create = u(x, &["cacheCreationInputTokens"]);
                    let (w5, w1) = (u(x, &["cacheCreationEphemeral5mInputTokens"]), u(x, &["cacheCreationEphemeral1hInputTokens"]));
                    let (w5, w1) = if w5 + w1 == 0 && create > 0 { (0, create) } else { (w5, w1) };
                    ModelCost {
                        model: model.clone(),
                        tokens: Tokens {
                            input: u(x, &["inputTokens"]),
                            output: u(x, &["outputTokens"]),
                            thinking: u(x, &["thinkingTokens"]),
                            cache_write_5m: w5,
                            cache_write_1h: w1,
                            cache_read: u(x, &["cacheReadInputTokens"]),
                        },
                        web_search: u(x, &["webSearchRequests"]),
                        cost_usd: x.get("costUSD").and_then(Value::as_f64).unwrap_or(0.0),
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    Some(CostState { session, total_usd: v.get("totalCostUSD").and_then(Value::as_f64).unwrap_or(0.0), models })
}

/// Âncora de janela de limite vinda da transcrição (mensagem de limite atingido).
#[derive(Debug, Clone, PartialEq)]
pub struct LimitHit {
    pub kind: String,
    pub resets_at: i64,
    pub ts: i64,
    pub owner: OwnerState,
}

// ---------------------------------------------------------------------------
// Varredura de um arquivo

/// Tudo que um arquivo rendeu numa passada (ainda não gravado).
struct Batch {
    account: String,
    path: String,
    dedup: String,
    events: Vec<(RawEvent, OwnerState)>,
    costs: Vec<CostState>,
    hits: Vec<LimitHit>,
    state: FileState,
    bytes: u64,
    read: bool,
    error: Option<String>,
}

fn empty_batch(account: &str, path: &Path) -> Batch {
    Batch {
        account: account.to_string(),
        path: path.to_string_lossy().to_string(),
        dedup: dedup_key(path),
        events: vec![],
        costs: vec![],
        hits: vec![],
        state: FileState::default(),
        bytes: 0,
        read: false,
        error: None,
    }
}

/// Lê o que falta de um arquivo e devolve o lote. Não toca no banco (pode rodar em paralelo).
fn scan_file(account: &str, path: &Path, prev: Option<FileState>, forgotten: bool) -> Batch {
    let mut b = empty_batch(account, path);
    let md = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(e) => {
            b.error = Some(e.to_string());
            return b;
        }
    };
    let (size, mtime) = (md.len() as i64, mtime_secs(&md));
    let mut owner = OwnerState::default();
    let mut offset = 0i64;
    if let Some(st) = prev.filter(|_| !forgotten) {
        if st.size == size && st.mtime == mtime {
            b.state = st;
            return b; // nada mudou
        }
        if size >= st.offset {
            offset = st.offset;
            owner = OwnerState::from_db(st.own_acct.clone(), st.own_org.clone(), &st.own_via);
        }
    }
    b.state = FileState { size, mtime, offset, ..Default::default() };

    let mut f = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) => {
            b.error = Some(e.to_string());
            return b;
        }
    };
    if let Err(e) = f.seek(SeekFrom::Start(offset as u64)) {
        b.error = Some(e.to_string());
        return b;
    }
    let mut rdr = BufReader::with_capacity(1 << 20, f);
    let mut tracker = OwnerTracker::new(owner);
    let mut consumed = 0i64;
    let mut raw = Vec::with_capacity(8 << 10);
    loop {
        raw.clear();
        match rdr.read_until(b'\n', &mut raw) {
            Ok(0) => break,
            // A última linha pode estar sendo escrita agora: só conta linha completa.
            Ok(_) if raw.last() != Some(&b'\n') => break,
            Ok(n) => {
                consumed += n as i64;
                let line = String::from_utf8_lossy(&raw);
                scan_line(&line, &mut tracker, &mut b);
            }
            Err(e) => {
                b.error = Some(e.to_string());
                break;
            }
        }
    }
    b.read = consumed > 0;
    b.bytes = consumed as u64;
    let st = tracker.state();
    b.state = FileState {
        size,
        mtime,
        offset: offset + consumed,
        own_acct: st.acct.clone(),
        own_org: st.org.clone(),
        own_via: st.via.as_str().to_string(),
    };
    b
}

/// Classifica uma linha. A ordem das checagens é por custo: substring antes de parsear.
fn scan_line(line: &str, tracker: &mut OwnerTracker, b: &mut Batch) {
    tracker.feed(line);
    if line.contains("\"usage\"") && top_fields(line, ["type"])[0] == Some("assistant") {
        if let Ok(v) = serde_json::from_str::<Value>(line) {
            if let Some(e) = parse_event(&v) {
                b.events.push((e, tracker.state().clone()));
                return;
            }
            // Mensagem sintética: pode ser o aviso de limite atingido, que dá o reset real.
            if let Some(h) = limit_hit_from(&v, tracker.state()) {
                b.hits.push(h);
            }
        }
        return;
    }
    if line.len() < 64 << 10 && line.contains("\"cost-state\"") {
        if let Ok(v) = serde_json::from_str::<Value>(line) {
            if v.get("type").and_then(Value::as_str) == Some("cost-state") {
                if let Some(c) = parse_cost_state(&v) {
                    b.costs.push(c);
                }
            }
        }
    }
}

/// Procura "You've hit your … limit — resets …" numa mensagem do assistente.
fn limit_hit_from(v: &Value, owner: &OwnerState) -> Option<LimitHit> {
    let ts = parse_ts(v.get("timestamp")?.as_str()?)?;
    let blocks = v.get("message")?.get("content")?.as_array()?;
    for b in blocks {
        let text = b.get("text").and_then(Value::as_str).unwrap_or("");
        if let Some((kind, resets_at)) = parse_limit_hit(text, ts) {
            return Some(LimitHit { kind, resets_at, ts, owner: owner.clone() });
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Gravação

/// Prioridade de um evento num conflito entre cópias/linhas de streaming:
/// dono declarado ganha de palpite; empatado, ganha quem tem mais tokens (a última
/// linha de streaming de uma mensagem é a completa).
fn score(e: &RawEvent, owner: &OwnerState) -> i64 {
    let declared = if owner.via.declared() { 1i64 } else { 0 };
    declared * 1_000_000_000_000 + (e.tokens.processed() as i64).min(999_999_999_999)
}

fn write_batches(store: &Store, batches: &[Batch]) -> Result<IndexStats> {
    let mut st = IndexStats::default();
    // Trechos de plano emprestado: valem por cima do que a transcrição declara, porque ali o
    // CLI não deixou rastro nenhum de qual credencial usou.
    let emprestados = store.borrows()?;
    let tx = store.conn.unchecked_transaction()?;
    {
        let mut ins_ev = tx.prepare_cached(
            "INSERT INTO usage_events(dedup,key,account,file,session,cwd,model,ts,own_acct,own_org,via,
                input,output,thinking,cache_w5m,cache_w1h,cache_read,web_search,web_fetch,sidechain,score)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21)
             ON CONFLICT(dedup,key) DO UPDATE SET
                account=excluded.account, file=excluded.file, session=excluded.session, cwd=excluded.cwd,
                model=excluded.model, ts=excluded.ts, own_acct=excluded.own_acct, own_org=excluded.own_org,
                via=excluded.via, input=excluded.input, output=excluded.output, thinking=excluded.thinking,
                cache_w5m=excluded.cache_w5m, cache_w1h=excluded.cache_w1h, cache_read=excluded.cache_read,
                web_search=excluded.web_search, web_fetch=excluded.web_fetch, sidechain=excluded.sidechain,
                score=excluded.score
             WHERE excluded.score >= usage_events.score",
        )?;
        let mut ins_tool = tx.prepare_cached(
            "INSERT OR IGNORE INTO tool_uses(dedup,id,account,file,session,cwd,ts,name,own_acct,own_org,via)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
        )?;
        let mut ins_cost = tx.prepare_cached(
            "INSERT INTO session_costs(session,model,account,ts,input,output,thinking,cache_read,cache_w5m,cache_w1h,
                cache_create,web_search,cost_usd,session_usd)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)
             ON CONFLICT(session,model) DO UPDATE SET
                account=excluded.account, ts=excluded.ts, input=excluded.input, output=excluded.output,
                thinking=excluded.thinking, cache_read=excluded.cache_read, cache_w5m=excluded.cache_w5m,
                cache_w1h=excluded.cache_w1h, cache_create=excluded.cache_create, web_search=excluded.web_search,
                cost_usd=excluded.cost_usd, session_usd=excluded.session_usd
             WHERE excluded.cost_usd >= session_costs.cost_usd",
        )?;
        let mut ins_hit =
            tx.prepare_cached("INSERT OR IGNORE INTO limit_hits(kind,resets_at,own_acct,own_org,account,ts) VALUES (?1,?2,?3,?4,?5,?6)")?;
        for b in batches {
            if b.read {
                st.files_read += 1;
                st.bytes_read += b.bytes;
            }
            for (e, owner) in &b.events {
                let emprestado = e
                    .session
                    .as_deref()
                    .and_then(|s| emprestados.get(s))
                    .and_then(|v| v.iter().find(|(_, _, de, ate)| e.ts >= *de && e.ts < *ate))
                    .map(|(acct, org, _, _)| OwnerState { acct: acct.clone(), org: org.clone(), via: Via::Lent });
                let owner = emprestado.as_ref().unwrap_or(owner);
                let t = e.tokens;
                let n = ins_ev.execute(params![
                    b.dedup,
                    e.key,
                    b.account,
                    b.path,
                    e.session,
                    e.cwd,
                    e.model,
                    e.ts,
                    owner.acct,
                    owner.org,
                    owner.via.as_str(),
                    t.input as i64,
                    t.output as i64,
                    t.thinking as i64,
                    t.cache_write_5m as i64,
                    t.cache_write_1h as i64,
                    t.cache_read as i64,
                    e.web_search as i64,
                    e.web_fetch as i64,
                    e.sidechain as i64,
                    score(e, owner),
                ])?;
                st.events += n;
                for (id, name) in &e.tools {
                    st.tool_uses += ins_tool.execute(params![
                        b.dedup,
                        id,
                        b.account,
                        b.path,
                        e.session,
                        e.cwd,
                        e.ts,
                        name,
                        owner.acct,
                        owner.org,
                        owner.via.as_str()
                    ])?;
                }
            }
            for c in &b.costs {
                for m in &c.models {
                    let t = m.tokens;
                    st.costs += ins_cost.execute(params![
                        c.session,
                        m.model,
                        b.account,
                        b.state.mtime,
                        t.input as i64,
                        t.output as i64,
                        t.thinking as i64,
                        t.cache_read as i64,
                        t.cache_write_5m as i64,
                        t.cache_write_1h as i64,
                        t.cache_write() as i64,
                        m.web_search as i64,
                        m.cost_usd,
                        c.total_usd,
                    ])?;
                }
            }
            for h in &b.hits {
                st.limit_hits += ins_hit.execute(params![h.kind, h.resets_at, h.owner.acct, h.owner.org, b.account, h.ts])?;
            }
        }
    }
    for b in batches {
        if b.error.is_none() {
            store.set_file_state(&b.account, &b.path, &b.state)?;
        }
    }
    tx.commit()?;
    Ok(st)
}

/// Indexa uma conta, chamando `on_progress` a cada lote de arquivos.
pub fn index_account_with<F: FnMut(Progress)>(store: &Store, acc: &Account, mut on_progress: F) -> Result<IndexStats> {
    let t0 = std::time::Instant::now();
    let files = all_jsonl(acc);
    let mut stats = IndexStats { files_seen: files.len(), ..Default::default() };
    let mut done = 0usize;
    for group in files.chunks(CHUNK) {
        // Estado anterior e arquivos reescritos: decidido antes, para a leitura ser só leitura.
        let prev: Vec<(Option<FileState>, bool)> = group
            .iter()
            .map(|p| {
                let key = p.to_string_lossy().to_string();
                let st = store.file_state(&acc.id, &key).ok().flatten();
                // Arquivo encolheu (reescrito): esquece o que veio dele e lê do zero.
                let shrunk = match (&st, std::fs::metadata(p)) {
                    (Some(s), Ok(md)) => (md.len() as i64) < s.offset,
                    _ => false,
                };
                if shrunk {
                    let _ = store.forget_file(&acc.id, &key, &dedup_key(p));
                }
                (st, shrunk)
            })
            .collect();
        let batches: Vec<Batch> = group.par_iter().zip(prev.into_par_iter()).map(|(p, (st, shrunk))| scan_file(&acc.id, p, st, shrunk)).collect();
        for b in batches.iter().filter(|b| b.error.is_some()) {
            eprintln!("aviso: {}: {}", b.path, b.error.as_deref().unwrap_or(""));
        }
        stats.merge(write_batches(store, &batches)?);
        done += group.len();
        on_progress(Progress { account: acc.id.clone(), files_done: done, files_total: files.len(), bytes_read: stats.bytes_read });
    }
    stats.millis = t0.elapsed().as_millis() as u64;
    stats.files_seen = files.len();
    Ok(stats)
}

pub fn index_account(store: &Store, acc: &Account) -> Result<IndexStats> {
    index_account_with(store, acc, |_| {})
}

/// Indexa várias contas com progresso (usado pela CLI e pela thread do app).
pub fn index_accounts<F: FnMut(Progress)>(store: &Store, accounts: &[Account], mut on_progress: F) -> Result<IndexStats> {
    let mut total = IndexStats::default();
    for a in accounts {
        total.merge(index_account_with(store, a, &mut on_progress)?);
    }
    Ok(total)
}

/// Compatibilidade: um [`UsageEvent`] cru, como ele fica no banco antes de resolver o dono.
pub fn event_of(raw: &RawEvent, account: &str, owner: &OwnerState) -> UsageEvent {
    UsageEvent {
        account: account.into(),
        source_account: account.into(),
        owner_acct: owner.acct.clone(),
        owner_org: owner.org.clone(),
        via: owner.via,
        session: raw.session.clone(),
        cwd: raw.cwd.clone(),
        model: raw.model.clone(),
        ts: raw.ts,
        tokens: raw.tokens,
        web_search: raw.web_search,
        web_fetch: raw.web_fetch,
        sidechain: raw.sidechain,
    }
}

/// Eventos sem dono declarado (`via = folder`), em quantidade: serve para a interface dizer
/// quanto do número é estimado.
pub fn guessed_share(store: &Store) -> Result<(i64, i64)> {
    let total: i64 = store.conn.query_row("SELECT count(*) FROM usage_events", [], |r| r.get(0))?;
    let guessed: i64 = store.conn.query_row("SELECT count(*) FROM usage_events WHERE via='folder'", [], |r| r.get(0))?;
    Ok((guessed, total))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::attribution::Identities;
    use std::io::Write;

    pub(crate) fn account(dir: &Path) -> Account {
        Account { id: "a".into(), name: "a".into(), config_dir: dir.to_string_lossy().into(), color: "#000".into(), default_model: None }
    }

    fn line(id: &str, req: &str, ts: &str, out: u64, tool: Option<&str>) -> String {
        let content = match tool {
            Some(t) => format!(r#"[{{"type":"tool_use","id":"tu_{id}","name":"{t}","input":{{}}}}]"#),
            None => r#"[{"type":"text","text":"x"}]"#.to_string(),
        };
        format!(
            r#"{{"parentUuid":null,"message":{{"model":"claude-opus-5-5","id":"{id}","type":"message","content":{content},"usage":{{"input_tokens":2,"cache_creation_input_tokens":100,"cache_read_input_tokens":1000,"output_tokens":{out},"output_tokens_details":{{"thinking_tokens":5}},"cache_creation":{{"ephemeral_5m_input_tokens":0,"ephemeral_1h_input_tokens":100}},"server_tool_use":{{"web_search_requests":1,"web_fetch_requests":0}}}}}},"requestId":"{req}","type":"assistant","uuid":"u{id}{out}","timestamp":"{ts}","cwd":"C:\\p","sessionId":"s1"}}"#
        )
    }

    #[test]
    fn incremental_and_dedup() {
        let dir = tempfile::tempdir().unwrap();
        let acc = account(dir.path());
        let pd = dir.path().join("projects").join("c--p");
        std::fs::create_dir_all(pd.join("s1").join("subagents")).unwrap();
        let f = pd.join("s1.jsonl");
        // Mesma mensagem em duas linhas (streaming): a última vale.
        let mut w = std::fs::File::create(&f).unwrap();
        writeln!(w, "{}", line("m1", "r1", "2026-11-01T10:00:00Z", 10, None)).unwrap();
        writeln!(w, "{}", line("m1", "r1", "2026-11-01T10:00:01Z", 50, Some("Bash"))).unwrap();
        drop(w);
        std::fs::write(pd.join("s1").join("subagents").join("agent-x.jsonl"), line("m9", "r9", "2026-11-01T11:00:00Z", 7, None) + "\n").unwrap();

        let store = Store::memory().unwrap();
        let st = index_account(&store, &acc).unwrap();
        assert_eq!(st.events, 3);
        let (n, out, w1h, ws): (i64, i64, i64, i64) = store
            .conn
            .query_row("SELECT count(*), sum(output), sum(cache_w1h), sum(web_search) FROM usage_events", [], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })
            .unwrap();
        assert_eq!((n, out, w1h, ws), (2, 57, 200, 2));
        let tools: i64 = store.conn.query_row("SELECT count(*) FROM tool_uses", [], |r| r.get(0)).unwrap();
        assert_eq!(tools, 1);
        // Sem `session-owner`: tudo é palpite pela pasta.
        assert_eq!(guessed_share(&store).unwrap(), (2, 2));

        // Nada mudou: não lê de novo.
        assert_eq!(index_account(&store, &acc).unwrap().files_read, 0);

        // Linha nova + linha incompleta no fim: só a completa entra.
        let mut w = std::fs::OpenOptions::new().append(true).open(&f).unwrap();
        writeln!(w, "{}", line("m2", "r2", "2026-11-01T12:00:00Z", 20, None)).unwrap();
        write!(w, "{{\"type\":\"assistant\",\"usage\"").unwrap();
        drop(w);
        let st = index_account(&store, &acc).unwrap();
        assert!(st.files_read <= 1);
        let n: i64 = store.conn.query_row("SELECT count(*) FROM usage_events", [], |r| r.get(0)).unwrap();
        assert_eq!(n, 3);
        // O offset parou antes da linha incompleta: ela entra quando for completada.
        let stt = store.file_state("a", &f.to_string_lossy()).unwrap().unwrap();
        assert!(stt.offset < stt.size);
    }

    /// Plano emprestado: o trecho em que o Tandem rodou a conversa com a credencial de outra
    /// conta vai para QUEM PAGOU, mesmo com a transcrição declarando a dona da pasta. Fora do
    /// trecho, vale o que a transcrição diz. (O CLI não deixa rastro da credencial emprestada,
    /// então sem isto o uso emprestado contava para a conta errada.)
    #[test]
    fn borrowed_plan_goes_to_the_payer() {
        let dir = tempfile::tempdir().unwrap();
        let acc = account(dir.path());
        let pd = dir.path().join("projects").join("c--p");
        std::fs::create_dir_all(&pd).unwrap();
        let mut w = std::fs::File::create(pd.join("s1.jsonl")).unwrap();
        // A dona da pasta declarada no começo, como o CLI faz.
        writeln!(
            w,
            r#"{{"type":"attachment","attachment":{{"type":"credential_org","organizationUuid":"org-dona"}},"timestamp":"2026-11-01T09:59:00Z"}}"#
        )
        .unwrap();
        writeln!(w, "{}", line("m1", "r1", "2026-11-01T10:00:00Z", 10, None)).unwrap(); // antes do empréstimo
        writeln!(w, "{}", line("m2", "r2", "2026-11-01T11:00:00Z", 20, Some("Bash"))).unwrap(); // durante
        writeln!(w, "{}", line("m3", "r3", "2026-11-01T13:00:00Z", 30, None)).unwrap(); // depois de voltar
        drop(w);

        let store = Store::memory().unwrap();
        let t = |h: &str| chrono::DateTime::parse_from_rfc3339(&format!("2026-11-01T{h}Z")).unwrap().timestamp();
        store.open_borrow("s1", "acc-pagou", "org-pagou", t("10:30:00")).unwrap();
        store.close_borrow("s1", t("12:00:00")).unwrap();
        index_account(&store, &acc).unwrap();

        let donos: Vec<(i64, String, String, String)> = store
            .conn
            .prepare("SELECT output, own_acct, own_org, via FROM usage_events ORDER BY ts")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert_eq!(donos[0], (10, "".into(), "org-dona".into(), "org".into()));
        assert_eq!(donos[1], (20, "acc-pagou".into(), "org-pagou".into(), "lent".into()));
        assert_eq!(donos[2], (30, "".into(), "org-dona".into(), "org".into()));
        // A ferramenta chamada no trecho emprestado também vai para quem pagou.
        let via: String = store.conn.query_row("SELECT via FROM tool_uses", [], |r| r.get(0)).unwrap();
        assert_eq!(via, "lent");
        // E o trecho emprestado é declarado, não palpite.
        assert!(Via::Lent.declared());
    }

    /// Um trecho que ficou aberto (app encerrado à força) é fechado quando outro começa.
    #[test]
    fn open_borrow_closes_a_dangling_one() {
        let store = Store::memory().unwrap();
        store.open_borrow("s1", "a1", "o1", 100).unwrap();
        store.open_borrow("s1", "a2", "o2", 200).unwrap();
        let mut v = store.borrows().unwrap().remove("s1").unwrap();
        v.sort_by_key(|x| x.2);
        assert_eq!(v, vec![("a1".into(), "o1".into(), 100, 200), ("a2".into(), "o2".into(), 200, i64::MAX)]);
    }

    #[test]
    fn cost_state_and_limit_hit_are_indexed() {
        let dir = tempfile::tempdir().unwrap();
        let acc = account(dir.path());
        let pd = dir.path().join("projects").join("c--p");
        std::fs::create_dir_all(&pd).unwrap();
        let cost = r#"{"type":"cost-state","sessionId":"s1","totalCostUSD":2.5,"modelUsage":{"claude-opus-5-5":{"inputTokens":4,"outputTokens":50,"thinkingTokens":5,"cacheReadInputTokens":1000,"cacheCreationInputTokens":200,"cacheCreationEphemeral5mInputTokens":0,"cacheCreationEphemeral1hInputTokens":200,"webSearchRequests":2,"costUSD":2.5}}}"#;
        let hit = r#"{"type":"assistant","timestamp":"2026-11-09T03:57:47.000Z","message":{"model":"<synthetic>","id":"x","content":[{"type":"text","text":"You've hit your 5-hour limit \u2014 resets 1:10am (America/Sao_Paulo)"}],"usage":{"input_tokens":0,"output_tokens":0}},"sessionId":"s1"}"#;
        std::fs::write(pd.join("s1.jsonl"), format!("{}\n{cost}\n{hit}\n", line("m1", "r1", "2026-11-09T03:00:00Z", 50, None))).unwrap();

        let store = Store::memory().unwrap();
        let st = index_account(&store, &acc).unwrap();
        assert_eq!((st.costs, st.limit_hits), (1, 1));
        let (model, usd, read): (String, f64, i64) =
            store.conn.query_row("SELECT model, cost_usd, cache_read FROM session_costs", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap();
        assert_eq!((model.as_str(), usd, read), ("claude-opus-5-5", 2.5, 1000));
        let (kind, resets): (String, i64) =
            store.conn.query_row("SELECT kind, resets_at FROM limit_hits", [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
        assert_eq!(kind, "five_hour");
        // O reset tem de cair depois do evento e dentro de 5h.
        let ts = parse_ts("2026-11-09T03:57:47.000Z").unwrap();
        assert!(resets > ts && resets <= ts + 5 * 3600, "reset {resets} vs ts {ts}");
    }

    /// Dono declarado, troca de organização no meio e cópia da mesma conversa em outra conta.
    #[test]
    fn declared_owner_boundaries_and_copies() {
        let dir = tempfile::tempdir().unwrap();
        let (acc_a, acc_b) = (account(&dir.path().join("a")), Account { id: "b".into(), ..account(&dir.path().join("b")) });
        let owner = r#"{"type":"session-owner","accountUuid":"acc-p","organizationUuid":"org-p","sessionId":"s1"}"#;
        let switch =
            r#"{"type":"attachment","attachment":{"type":"credential_org","organizationUuid":"org-trabalho"},"timestamp":"2026-11-03T17:56:57.203Z"}"#;
        let text = format!(
            "{}\n{owner}\n{}\n{switch}\n{}\n",
            line("m0", "r0", "2026-11-01T09:00:00Z", 1, None), // antes de tudo: palpite
            line("m1", "r1", "2026-11-01T10:00:00Z", 10, None),
            line("m2", "r2", "2026-11-03T18:00:00Z", 20, None)
        );
        for (acc, sub) in [(&acc_a, "c--p"), (&acc_b, "c--p-workspace")] {
            let pd = acc.dir().join("projects").join(sub);
            std::fs::create_dir_all(&pd).unwrap();
            std::fs::write(pd.join("s1.jsonl"), &text).unwrap();
        }
        let store = Store::memory().unwrap();
        index_account(&store, &acc_a).unwrap();
        index_account(&store, &acc_b).unwrap();

        // Três eventos, não seis: a cópia não conta de novo.
        let rows: Vec<(String, String, String)> = store
            .conn
            .prepare("SELECT key, via, own_org FROM usage_events ORDER BY ts")
            .unwrap()
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0], ("m0:r0".into(), "folder".into(), "".into()));
        assert_eq!(rows[1], ("m1:r1".into(), "owner".into(), "org-p".into()));
        assert_eq!(rows[2], ("m2:r2".into(), "org".into(), "org-trabalho".into()));
        assert_eq!(guessed_share(&store).unwrap(), (1, 3));

        // A identidade resolve para a conta configurada, não para a pasta onde o arquivo está.
        let ids = Identities {
            list: vec![
                (
                    "pessoal".into(),
                    crate::accounts::Identity { account_uuid: Some("acc-p".into()), organization_uuid: Some("org-p".into()), ..Default::default() },
                ),
                ("trabalho".into(), crate::accounts::Identity { organization_uuid: Some("org-trabalho".into()), ..Default::default() }),
            ],
        };
        assert_eq!(ids.account_of("acc-p", "org-p"), Some("pessoal"));
        assert_eq!(ids.account_of("", "org-trabalho"), Some("trabalho"));
    }
}
