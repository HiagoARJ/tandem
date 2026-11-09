//! Agregações sobre `usage_events`: séries por hora/dia/semana/mês, médias, picos,
//! blocos de 5h (ancorados no reset real quando ele é conhecido) com burn rate e projeção,
//! rankings, heatmap, custo e qualidade da atribuição. Tudo em horário local.
//!
//! ## Atribuição resolvida na consulta, não na indexação
//! O banco guarda **o que a transcrição disse** (`own_acct`, `own_org`, `via`). Quem é a conta
//! do Relay dona disso é decidido aqui, a cada consulta:
//!
//! - identidade declarada → a conta configurada com aquela identidade (conta + organização);
//! - nada declarado (`via = folder`) → a regra de pasta atual (uso **estimado**).
//!
//! Consequência prática: **mudar uma regra de pasta não reescreve o passado** de conversas
//! com dono declarado — só muda o palpite das que não têm dono. E como a deduplicação é por
//! conversa (ver [`super::attribution::dedup_key`]), nada conta duas vezes nem desaparece.

use super::attribution::{Identities, Via};
use super::limits::Anchor;
use super::pricing::Pricing;
use super::{Tokens, UsageEvent};
use crate::config::Config;
use crate::paths::has_prefix;
use crate::store::Store;
use anyhow::Result;
use chrono::{DateTime, Datelike, Duration, Local, TimeZone, Timelike, Utc};
use rusqlite::params_from_iter;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Filter {
    pub accounts: Option<Vec<String>>,
    /// Prefixo de pasta do projeto.
    pub project: Option<String>,
    pub session: Option<String>,
    /// Prefixo do id do modelo.
    pub model: Option<String>,
    pub from: Option<i64>,
    pub to: Option<i64>,
    /// Só eventos com dono declarado (descarta o que é palpite pela pasta).
    #[serde(default)]
    pub declared_only: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Granularity {
    Hour,
    Day,
    Week,
    Month,
}

fn sql_filter(f: &Filter, ts_col: &str) -> (String, Vec<rusqlite::types::Value>) {
    let mut w = vec!["1=1".to_string()];
    let mut p: Vec<rusqlite::types::Value> = vec![];
    if let Some(s) = &f.session {
        w.push("session = ?".into());
        p.push(s.clone().into());
    }
    if let Some(v) = f.from {
        w.push(format!("{ts_col} >= ?"));
        p.push(v.into());
    }
    if let Some(v) = f.to {
        w.push(format!("{ts_col} < ?"));
        p.push(v.into());
    }
    if f.declared_only {
        w.push("via <> 'folder'".into());
    }
    (w.join(" AND "), p)
}

/// Decide a conta dona de um evento: identidade declarada > regra de pasta.
/// `source` é a pasta de conta onde a transcrição estava (último recurso).
fn owner_account(cfg: &Config, ids: &Identities, acct: &str, org: &str, via: Via, cwd: Option<&str>, source: &str) -> String {
    if via.declared() {
        if let Some(id) = ids.account_of(acct, org) {
            return id.to_string();
        }
        // Identidade declarada que não é de nenhuma conta configurada: não sumir com o uso.
        // Fica na conta de onde o arquivo veio, e `by_identity` mostra de quem é.
    }
    match cwd {
        Some(c) => cfg.account_for(c).id.clone(),
        None => cfg.account(source).map(|a| a.id.clone()).unwrap_or_else(|| cfg.default_account.clone()),
    }
}

/// Carrega os eventos do intervalo já com o dono resolvido e os filtros aplicados.
pub fn load_events(store: &Store, cfg: &Config, f: &Filter) -> Result<Vec<UsageEvent>> {
    load_events_with(store, cfg, &Identities::load(cfg), f)
}

/// Mesma coisa, reaproveitando identidades já lidas (evita reler o `.claude.json`).
pub fn load_events_with(store: &Store, cfg: &Config, ids: &Identities, f: &Filter) -> Result<Vec<UsageEvent>> {
    let (w, p) = sql_filter(f, "ts");
    let mut st = store.conn.prepare(&format!(
        "SELECT account, session, cwd, model, ts, input, output, thinking, cache_w5m, cache_w1h, cache_read,
                web_search, web_fetch, sidechain, own_acct, own_org, via FROM usage_events WHERE {w} ORDER BY ts"
    ))?;
    let rows = st.query_map(params_from_iter(p), |r| {
        let g = |i: usize| r.get::<_, i64>(i).map(|v| v as u64);
        let source: String = r.get(0)?;
        let (acct, org, via): (String, String, String) = (r.get(14)?, r.get(15)?, r.get(16)?);
        Ok(UsageEvent {
            account: String::new(), // resolvido abaixo (precisa da config)
            source_account: source,
            owner_acct: acct,
            owner_org: org,
            via: Via::parse(&via),
            session: r.get(1)?,
            cwd: r.get(2)?,
            model: r.get(3)?,
            ts: r.get(4)?,
            tokens: Tokens { input: g(5)?, output: g(6)?, thinking: g(7)?, cache_write_5m: g(8)?, cache_write_1h: g(9)?, cache_read: g(10)? },
            web_search: g(11)?,
            web_fetch: g(12)?,
            sidechain: r.get::<_, i64>(13)? != 0,
        })
    })?;
    let mut out = vec![];
    for e in rows {
        let mut e = e?;
        e.account = owner_account(cfg, ids, &e.owner_acct, &e.owner_org, e.via, e.cwd.as_deref(), &e.source_account);
        if let Some(a) = &f.accounts {
            if !a.is_empty() && !a.contains(&e.account) {
                continue;
            }
        }
        if let Some(pre) = &f.project {
            if !e.cwd.as_deref().is_some_and(|c| has_prefix(c, pre)) {
                continue;
            }
        }
        if let Some(m) = &f.model {
            if !e.model.as_deref().is_some_and(|x| x.starts_with(m.as_str())) {
                continue;
            }
        }
        out.push(e);
    }
    Ok(out)
}

pub fn load_tools(store: &Store, cfg: &Config, f: &Filter) -> Result<Vec<(String, u64)>> {
    let ids = Identities::load(cfg);
    let (w, p) = sql_filter(f, "ts");
    let mut st = store.conn.prepare(&format!("SELECT account, cwd, name, own_acct, own_org, via FROM tool_uses WHERE {w}"))?;
    let mut counts: HashMap<String, u64> = HashMap::new();
    let rows = st.query_map(params_from_iter(p), |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, String>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, String>(5)?,
        ))
    })?;
    for row in rows {
        let (source, cwd, name, acct, org, via) = row?;
        let account = owner_account(cfg, &ids, &acct, &org, Via::parse(&via), cwd.as_deref(), &source);
        let ok = f.accounts.as_ref().map_or(true, |a| a.is_empty() || a.contains(&account))
            && f.project.as_deref().map_or(true, |pre| cwd.as_deref().is_some_and(|c| has_prefix(c, pre)));
        if ok {
            *counts.entry(name).or_default() += 1;
        }
    }
    let mut v: Vec<_> = counts.into_iter().collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    Ok(v)
}

// ---------------------------------------------------------------------------
// Somas

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Sum {
    pub tokens: Tokens,
    pub requests: u64,
    /// Custo equivalente em API pela tabela de preços (estimativa).
    pub cost_usd: f64,
    /// **Tokens novos** (entrada + saída + escrita de cache): o número que importa.
    pub new_tokens: u64,
    /// Tudo que a API processou, inclusive leitura de cache.
    pub processed: u64,
}

impl Sum {
    fn add(&mut self, e: &UsageEvent, pricing: &Pricing) {
        self.tokens += e.tokens;
        self.requests += 1;
        self.cost_usd += pricing.cost(e.model.as_deref(), &e.tokens).unwrap_or(0.0);
        self.new_tokens = self.tokens.new_tokens();
        self.processed = self.tokens.processed();
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Bucket {
    pub label: String,
    pub start: i64,
    pub sum: Sum,
}

/// Médias. **Todas em tokens novos** (o que pesa no plano), não em tokens processados.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Averages {
    pub per_active_hour: f64,
    pub per_elapsed_hour: f64,
    pub per_active_day: f64,
    pub per_calendar_day: f64,
    pub per_week: f64,
    pub per_request: f64,
    pub per_session: f64,
    pub active_hours: u64,
    pub active_days: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Peaks {
    pub hour: Option<(String, u64)>,
    pub day: Option<(String, u64)>,
    pub session: Option<(String, u64)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Block {
    pub account: String,
    pub start: i64,
    pub end: i64,
    pub first: i64,
    pub last: i64,
    pub sum: Sum,
    pub active: bool,
    /// Tokens novos/minuto entre o primeiro e o último evento do bloco.
    pub burn_per_min: f64,
    /// Tokens novos previstos ao fim do bloco no ritmo atual (só bloco ativo).
    pub projected_total: Option<u64>,
    /// `true` quando o fim do bloco é o `resets_at` que a API informou; `false` quando a
    /// janela foi reconstruída pelos horários dos eventos (estimativa).
    pub anchored: bool,
    /// `snapshot`, `hit` (âncora real) ou `estimado`.
    pub source: String,
}

/// Qualidade da atribuição do relatório: quanto do número é declarado pela transcrição e
/// quanto é palpite pela pasta.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AttributionView {
    pub declared_requests: u64,
    pub guessed_requests: u64,
    pub declared_new_tokens: u64,
    pub guessed_new_tokens: u64,
    /// Fração (0 a 1) dos tokens novos com dono declarado. 1,0 = nada é palpite.
    pub declared_ratio: f64,
    /// Soma por via: `owner`, `org`, `folder`.
    pub by_via: Vec<(String, Sum)>,
}

/// Uma identidade (conta + organização do Claude) que apareceu no relatório.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IdentityRow {
    pub account_uuid: String,
    pub organization_uuid: String,
    /// E-mail e organização, quando a conta está configurada.
    pub label: String,
    /// Conta do Relay a que foi atribuída.
    pub account: String,
    pub declared: bool,
}

/// De onde veio o custo mostrado.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CostSource {
    /// Tudo veio do `cost-state` gravado pelo CLI.
    Official,
    /// Tudo foi estimado pela tabela de preços.
    Estimated,
    /// Parte oficial, parte estimada.
    Mixed,
}

impl CostSource {
    pub fn label(self) -> &'static str {
        match self {
            CostSource::Official => "oficial (cost-state)",
            CostSource::Estimated => "estimado (tabela de preços)",
            CostSource::Mixed => "oficial + estimado",
        }
    }
}

/// Custo com a origem explícita. Conversas inteiramente dentro do intervalo usam o total
/// oficial do CLI; o resto é estimado pela tabela de preços.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CostView {
    pub total_usd: f64,
    pub official_usd: f64,
    pub estimated_usd: f64,
    pub sessions_official: usize,
    pub sessions_estimated: usize,
    pub source: CostSource,
}

impl Default for CostView {
    fn default() -> Self {
        Self { total_usd: 0.0, official_usd: 0.0, estimated_usd: 0.0, sessions_official: 0, sessions_estimated: 0, source: CostSource::Estimated }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Report {
    pub total: Sum,
    pub web_search: u64,
    pub web_fetch: u64,
    pub sessions: usize,
    pub cache_hit_ratio: f64,
    pub first_ts: Option<i64>,
    pub last_ts: Option<i64>,
    pub series: Vec<Bucket>,
    pub averages: Averages,
    pub peaks: Peaks,
    pub blocks: Vec<Block>,
    pub by_account: Vec<(String, Sum)>,
    pub by_model: Vec<(String, Sum)>,
    pub by_project: Vec<(String, Sum)>,
    pub by_session: Vec<(String, Sum)>,
    /// Soma por identidade do Claude que realmente rodou (dono declarado).
    pub by_identity: Vec<(IdentityRow, Sum)>,
    pub tools: Vec<(String, u64)>,
    /// [dia da semana 0=seg][hora] -> tokens novos.
    pub heatmap: Vec<Vec<u64>>,
    /// Quanto do relatório é declarado e quanto é estimado.
    pub attribution: AttributionView,
    /// Custo com origem (oficial do CLI onde houver).
    pub cost: CostView,
    /// Qual número os rankings e as médias usam. Hoje sempre `new_tokens`.
    pub primary_metric: String,
}

fn local(ts: i64) -> DateTime<Local> {
    Local.timestamp_opt(ts, 0).single().unwrap_or_else(|| Utc.timestamp_opt(ts, 0).unwrap().with_timezone(&Local))
}

pub fn bucket_of(ts: i64, g: Granularity) -> (String, i64) {
    let d = local(ts);
    let midnight =
        |dt: DateTime<Local>| Local.with_ymd_and_hms(dt.year(), dt.month(), dt.day(), 0, 0, 0).earliest().map_or(dt.timestamp(), |x| x.timestamp());
    match g {
        Granularity::Hour => {
            let start = d.timestamp() - (d.minute() * 60 + d.second()) as i64;
            (d.format("%Y-%m-%d %H:00").to_string(), start)
        }
        Granularity::Day => (d.format("%Y-%m-%d").to_string(), midnight(d)),
        Granularity::Week => {
            let monday = d - Duration::days(d.weekday().num_days_from_monday() as i64);
            let iso = d.iso_week();
            (format!("{}-S{:02} ({})", iso.year(), iso.week(), monday.format("%d/%m")), midnight(monday))
        }
        Granularity::Month => {
            let start = Local.with_ymd_and_hms(d.year(), d.month(), 1, 0, 0, 0).earliest().map_or(0, |x| x.timestamp());
            (d.format("%Y-%m").to_string(), start)
        }
    }
}

pub const BLOCK: i64 = 5 * 3600;

/// Blocos de 5h por conta.
///
/// Quando a API informou o `resets_at` de uma janela (cache do CLI, `rate_limit_event` ou a
/// mensagem "hit your 5-hour limit" da transcrição), o bloco é **o intervalo real**
/// `[resets_at - 5h, resets_at)` e sai marcado com `anchored = true`. Onde não há âncora,
/// vale a heurística antiga (começa na hora cheia do primeiro evento e dura 5h), marcada
/// como estimativa — e truncada para não invadir uma janela real seguinte.
pub fn blocks(events: &[UsageEvent], pricing: &Pricing, now: i64, anchors: &[Anchor]) -> Vec<Block> {
    let mut by_acc: BTreeMap<&str, Vec<&UsageEvent>> = BTreeMap::new();
    for e in events {
        by_acc.entry(&e.account).or_default().push(e);
    }
    let mut out = vec![];
    for (acc, mut evs) in by_acc {
        evs.sort_by_key(|e| e.ts);
        let mut anch: Vec<&Anchor> = anchors.iter().filter(|a| a.account == acc).collect();
        anch.sort_by_key(|a| a.resets_at);
        // Janela real que contém o evento.
        let window_of = |ts: i64| anch.iter().find(|a| ts >= a.resets_at - BLOCK && ts < a.resets_at).copied();
        // Começo da próxima janela real depois de `ts` (para truncar a estimativa).
        let next_window = |ts: i64| anch.iter().map(|a| a.resets_at - BLOCK).filter(|s| *s > ts).min();
        // Fim da janela real anterior (a estimativa não pode começar antes dele).
        let prev_window_end = |ts: i64| anch.iter().map(|a| a.resets_at).filter(|r| *r <= ts).max();
        let mut cur: Option<(Block, Option<i64>)> = None; // (bloco, reset da âncora)
        for e in evs {
            let win = window_of(e.ts);
            let new = match &cur {
                None => true,
                Some((b, anchor)) => match (win, anchor) {
                    // Janela real diferente da atual (ou saiu de uma estimativa para uma real).
                    (Some(w), Some(a)) => w.resets_at != *a,
                    (Some(_), None) | (None, Some(_)) => true,
                    (None, None) => e.ts >= b.end || e.ts - b.last >= BLOCK,
                },
            };
            if new {
                if let Some((b, _)) = cur.take() {
                    out.push(b);
                }
                let (start, end, anchored, source) = match win {
                    Some(a) => (a.resets_at - BLOCK, a.resets_at, true, a.from.clone()),
                    None => {
                        let s = (e.ts - e.ts.rem_euclid(3600)).max(prev_window_end(e.ts).unwrap_or(i64::MIN));
                        let end = next_window(s).map_or(s + BLOCK, |n| n.min(s + BLOCK));
                        (s, end, false, "estimado".to_string())
                    }
                };
                cur = Some((
                    Block {
                        account: acc.into(),
                        start,
                        end,
                        first: e.ts,
                        last: e.ts,
                        sum: Sum::default(),
                        active: false,
                        burn_per_min: 0.0,
                        projected_total: None,
                        anchored,
                        source,
                    },
                    win.map(|a| a.resets_at),
                ));
            }
            let (b, _) = cur.as_mut().unwrap();
            b.last = e.ts;
            b.sum.add(e, pricing);
        }
        if let Some((b, _)) = cur {
            out.push(b);
        }
    }
    for b in &mut out {
        let mins = ((b.last - b.first) as f64 / 60.0).max(1.0);
        b.burn_per_min = b.sum.tokens.new_tokens() as f64 / mins;
        b.active = now < b.end && now - b.last < BLOCK;
        if b.active {
            let left = ((b.end - now) as f64 / 60.0).max(0.0);
            b.projected_total = Some(b.sum.tokens.new_tokens() + (b.burn_per_min * left) as u64);
        }
    }
    out.sort_by_key(|b| (b.start, b.account.clone()));
    out
}

fn ranked(map: HashMap<String, Sum>) -> Vec<(String, Sum)> {
    let mut v: Vec<_> = map.into_iter().collect();
    v.sort_by(|a, b| b.1.tokens.new_tokens().cmp(&a.1.tokens.new_tokens()).then(a.0.cmp(&b.0)));
    v
}

/// Quão longe o `cost-state` pode estar de cobrir a conversa inteira para o total oficial
/// ainda valer. Medido no `cache_read`, que é o campo em que as duas contagens batem
/// (nos dados reais, dentro de ~2%); já a criação de cache divergia bastante.
pub const COST_STATE_TOLERANCE: f64 = 0.10;

/// Totais oficiais (`cost-state`) das conversas pedidas. O custo oficial só é utilizável
/// quando **as duas condições** valem:
///
/// 1. a conversa cabe inteira no intervalo pedido (senão o total é de mais tempo que o filtro);
/// 2. o `cost-state` cobre a conversa inteira. Ele é um acumulador que o CLI grava de vez em
///    quando, então numa conversa ainda aberta ele fica parado num instante anterior. A
///    checagem compara o `cache_read` oficial com o indexado.
pub fn official_costs(store: &Store, sessions: &[String], range: (Option<i64>, Option<i64>)) -> Result<HashMap<String, (f64, bool)>> {
    let mut out = HashMap::new();
    if sessions.is_empty() {
        return Ok(out);
    }
    let mut cost = store.conn.prepare("SELECT session_usd, SUM(cache_read) FROM session_costs WHERE session=?1")?;
    let mut span = store.conn.prepare("SELECT MIN(ts), MAX(ts), SUM(cache_read) FROM usage_events WHERE session=?1")?;
    for s in sessions {
        let row: (Option<f64>, Option<i64>) = cost.query_row(rusqlite::params![s], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let (Some(usd), Some(off_read)) = row else { continue };
        let (lo, hi, idx_read): (Option<i64>, Option<i64>, Option<i64>) =
            span.query_row(rusqlite::params![s], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        let inside = match (lo, hi) {
            (Some(lo), Some(hi)) => range.0.map_or(true, |f| lo >= f) && range.1.map_or(true, |t| hi < t),
            _ => false,
        };
        let complete = match idx_read.unwrap_or(0) {
            0 => off_read == 0,
            idx => ((off_read - idx).abs() as f64 / idx as f64) <= COST_STATE_TOLERANCE,
        };
        out.insert(s.clone(), (usd, inside && complete));
    }
    Ok(out)
}

/// Monta o [`CostView`]: oficial onde a conversa cabe inteira no intervalo, estimado no resto.
fn cost_view(by_session: &[(String, Sum)], official: &HashMap<String, (f64, bool)>) -> CostView {
    let mut v = CostView::default();
    for (s, sum) in by_session {
        match official.get(s) {
            Some((usd, true)) => {
                v.official_usd += usd;
                v.sessions_official += 1;
            }
            _ => {
                v.estimated_usd += sum.cost_usd;
                v.sessions_estimated += 1;
            }
        }
    }
    v.total_usd = v.official_usd + v.estimated_usd;
    v.source = match (v.sessions_official, v.sessions_estimated) {
        (0, _) => CostSource::Estimated,
        (_, 0) => CostSource::Official,
        _ => CostSource::Mixed,
    };
    v
}

pub fn report(
    events: &[UsageEvent],
    tools: Vec<(String, u64)>,
    g: Granularity,
    pricing: &Pricing,
    now: i64,
    range: (Option<i64>, Option<i64>),
    anchors: &[Anchor],
    ids: &Identities,
) -> Report {
    let mut r = Report { tools, heatmap: vec![vec![0; 24]; 7], primary_metric: "new_tokens".into(), ..Default::default() };
    let mut series: BTreeMap<i64, Bucket> = BTreeMap::new();
    let (mut hours, mut days): (HashMap<i64, (String, u64)>, HashMap<i64, (String, u64)>) = (HashMap::new(), HashMap::new());
    let (mut acc, mut model, mut proj, mut sess) = (HashMap::new(), HashMap::new(), HashMap::new(), HashMap::new());
    let mut sessions = HashSet::new();
    let mut proj_names: HashMap<String, String> = HashMap::new();
    let mut ident: HashMap<(String, String), (IdentityRow, Sum)> = HashMap::new();
    let mut via: HashMap<String, Sum> = HashMap::new();
    for e in events {
        let weight = e.tokens.new_tokens();
        r.total.add(e, pricing);
        r.web_search += e.web_search;
        r.web_fetch += e.web_fetch;
        r.first_ts = Some(r.first_ts.map_or(e.ts, |x: i64| x.min(e.ts)));
        r.last_ts = Some(r.last_ts.map_or(e.ts, |x: i64| x.max(e.ts)));
        let (label, start) = bucket_of(e.ts, g);
        series.entry(start).or_insert_with(|| Bucket { label, start, sum: Sum::default() }).sum.add(e, pricing);
        let (hl, hs) = bucket_of(e.ts, Granularity::Hour);
        hours.entry(hs).or_insert((hl, 0)).1 += weight;
        let (dl, ds) = bucket_of(e.ts, Granularity::Day);
        days.entry(ds).or_insert((dl, 0)).1 += weight;
        let d = local(e.ts);
        r.heatmap[d.weekday().num_days_from_monday() as usize][d.hour() as usize] += weight;
        acc.entry(e.account.clone()).or_insert_with(Sum::default).add(e, pricing);
        model.entry(e.model.clone().unwrap_or_else(|| "?".into())).or_insert_with(Sum::default).add(e, pricing);
        // Mesmo projeto pode aparecer como `C:\` e `c:\`: agrupa pelo caminho normalizado.
        let cwd = e.cwd.clone().unwrap_or_else(|| "?".into());
        let shown = proj_names.entry(crate::paths::norm(&cwd)).or_insert(cwd).clone();
        proj.entry(shown).or_insert_with(Sum::default).add(e, pricing);
        if let Some(s) = &e.session {
            sessions.insert(s.clone());
            sess.entry(s.clone()).or_insert_with(Sum::default).add(e, pricing);
        }
        // A mesma identidade aparece de duas formas: `session-owner` traz conta+organização e
        // `credential_org` traz só a organização. Agrupa pela identidade configurada para não
        // virar duas linhas da mesma pessoa.
        let key = match ids.identity_of(&e.owner_acct, &e.owner_org) {
            Some(i) => (i.account_uuid.clone().unwrap_or_default(), i.organization_uuid.clone().unwrap_or_default()),
            None => (e.owner_acct.clone(), e.owner_org.clone()),
        };
        ident
            .entry(key.clone())
            .or_insert_with(|| {
                (
                    IdentityRow {
                        account_uuid: key.0.clone(),
                        organization_uuid: key.1.clone(),
                        label: if e.via.declared() { ids.label_of(&e.owner_acct, &e.owner_org) } else { "sem dono declarado".into() },
                        account: e.account.clone(),
                        declared: e.via.declared(),
                    },
                    Sum::default(),
                )
            })
            .1
            .add(e, pricing);
        via.entry(e.via.as_str().to_string()).or_insert_with(Sum::default).add(e, pricing);
        if e.via.declared() {
            r.attribution.declared_requests += 1;
            r.attribution.declared_new_tokens += weight;
        } else {
            r.attribution.guessed_requests += 1;
            r.attribution.guessed_new_tokens += weight;
        }
    }
    r.series = series.into_values().collect();
    r.sessions = sessions.len();
    r.cache_hit_ratio = r.total.tokens.cache_hit_ratio();
    r.by_account = ranked(acc);
    r.by_model = ranked(model);
    r.by_project = ranked(proj);
    r.by_session = ranked(sess);
    let mut idents: Vec<_> = ident.into_values().collect();
    idents.sort_by(|a, b| b.1.tokens.new_tokens().cmp(&a.1.tokens.new_tokens()));
    r.by_identity = idents;
    r.attribution.by_via = ranked(via);
    let declared_total = r.attribution.declared_new_tokens + r.attribution.guessed_new_tokens;
    r.attribution.declared_ratio = if declared_total == 0 { 1.0 } else { r.attribution.declared_new_tokens as f64 / declared_total as f64 };
    r.blocks = blocks(events, pricing, now, anchors);

    let total = r.total.tokens.new_tokens() as f64;
    if let (Some(first), Some(last)) = (r.first_ts, r.last_ts) {
        let from = range.0.unwrap_or(first);
        let to = range.1.unwrap_or(now).min(now).max(last);
        let elapsed_h = ((to - from) as f64 / 3600.0).max(1.0);
        let cal_days = (elapsed_h / 24.0).max(1.0);
        r.averages = Averages {
            per_active_hour: total / hours.len().max(1) as f64,
            per_elapsed_hour: total / elapsed_h,
            per_active_day: total / days.len().max(1) as f64,
            per_calendar_day: total / cal_days,
            per_week: total / (cal_days / 7.0).max(1.0),
            per_request: total / r.total.requests.max(1) as f64,
            per_session: total / r.sessions.max(1) as f64,
            active_hours: hours.len() as u64,
            active_days: days.len() as u64,
        };
    }
    r.peaks = Peaks {
        hour: hours.into_values().max_by_key(|x| x.1),
        day: days.into_values().max_by_key(|x| x.1),
        session: r.by_session.first().map(|(s, v)| (s.clone(), v.tokens.new_tokens())),
    };
    r
}

/// Atalho: carrega, agrega, ancora os blocos e reconcilia o custo.
pub fn build(store: &Store, cfg: &Config, f: &Filter, g: Granularity) -> Result<Report> {
    let ids = Identities::load(cfg);
    let events = load_events_with(store, cfg, &ids, f)?;
    let tools = load_tools(store, cfg, f)?;
    let resolve = |acct: &str, org: &str, folder: &str| -> String {
        ids.account_of(acct, org).map(String::from).unwrap_or_else(|| folder.to_string())
    };
    let anchors = super::limits::window_anchors(store, "five_hour", &resolve)?;
    let mut r = report(&events, tools, g, &Pricing::load(), Utc::now().timestamp(), (f.from, f.to), &anchors, &ids);
    let ids_list: Vec<String> = r.by_session.iter().map(|(s, _)| s.clone()).collect();
    let official = official_costs(store, &ids_list, (f.from, f.to))?;
    r.cost = cost_view(&r.by_session, &official);
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::accounts::Identity;

    fn ev(acc: &str, cwd: &str, ts: i64, out: u64) -> UsageEvent {
        UsageEvent {
            account: acc.into(),
            source_account: acc.into(),
            owner_acct: String::new(),
            owner_org: String::new(),
            via: Via::Folder,
            session: Some(format!("s-{acc}")),
            cwd: Some(cwd.into()),
            model: Some("claude-opus-5-5".into()),
            ts,
            tokens: Tokens { input: 10, output: out, ..Default::default() },
            web_search: 0,
            web_fetch: 0,
            sidechain: false,
        }
    }

    #[test]
    fn five_hour_blocks_heuristic() {
        let p = Pricing::default();
        let t0 = 1_700_000_000 - 1_700_000_000 % 3600; // hora cheia
        let evs = vec![
            ev("a", "x", t0 + 600, 100),
            ev("a", "x", t0 + 3 * 3600, 100),
            ev("a", "x", t0 + 5 * 3600 + 60, 100), // passou do fim -> bloco novo
            ev("b", "y", t0 + 700, 50),            // outra conta, bloco próprio
        ];
        let bl = blocks(&evs, &p, t0 + 5 * 3600 + 120, &[]);
        assert_eq!(bl.len(), 3);
        let a: Vec<_> = bl.iter().filter(|b| b.account == "a").collect();
        assert_eq!(a[0].sum.requests, 2);
        assert_eq!(a[1].start, t0 + 5 * 3600);
        assert!(a[1].active && a[1].projected_total.is_some());
        assert!(!a[0].active);
        assert!(bl.iter().all(|b| !b.anchored && b.source == "estimado"));
    }

    /// Com o reset real, o bloco é a janela de verdade — e não a hora cheia do 1º evento.
    #[test]
    fn five_hour_blocks_anchored_on_real_reset() {
        let p = Pricing::default();
        let reset = 1_700_010_000; // 11:40 em UTC, nada de hora cheia
        let anchors = vec![
            Anchor { account: "a".into(), kind: "five_hour".into(), resets_at: reset, from: "hit".into() },
            Anchor { account: "a".into(), kind: "five_hour".into(), resets_at: reset + BLOCK, from: "snapshot".into() },
        ];
        let evs = vec![
            ev("a", "x", reset - BLOCK + 10, 100),  // 1ª janela real
            ev("a", "x", reset - 60, 100),          // ainda na 1ª
            ev("a", "x", reset + 60, 100),          // já na 2ª
            ev("a", "x", reset + 9 * 3600, 100),    // fora de qualquer âncora -> estimativa
        ];
        let bl = blocks(&evs, &p, reset + 9 * 3600 + 60, &anchors);
        assert_eq!(bl.len(), 3, "{bl:#?}");
        assert_eq!((bl[0].start, bl[0].end, bl[0].anchored), (reset - BLOCK, reset, true));
        assert_eq!(bl[0].sum.requests, 2);
        assert_eq!((bl[1].start, bl[1].end, bl[1].anchored), (reset, reset + BLOCK, true));
        assert_eq!(bl[1].source, "snapshot");
        assert!(!bl[2].anchored && bl[2].source == "estimado");
        // Blocos não se sobrepõem.
        assert!(bl.windows(2).all(|w| w[0].end <= w[1].start));
    }

    /// Uma estimativa não invade a janela real seguinte.
    #[test]
    fn heuristic_block_is_truncated_by_next_real_window() {
        let p = Pricing::default();
        let t0 = 1_700_000_000 - 1_700_000_000 % 3600;
        let anchors = vec![Anchor { account: "a".into(), kind: "five_hour".into(), resets_at: t0 + 2 * BLOCK, from: "hit".into() }];
        let bl = blocks(&[ev("a", "x", t0 + 60, 10)], &p, t0 + 120, &anchors);
        assert_eq!(bl.len(), 1);
        assert_eq!(bl[0].end, t0 + BLOCK, "a janela real começa em t0+5h, então a estimativa para lá");
        assert!(!bl[0].anchored);
    }

    fn ids() -> Identities {
        Identities {
            list: vec![
                ("pessoal".into(), Identity { account_uuid: Some("acc-p".into()), organization_uuid: Some("org-p".into()), ..Default::default() }),
                ("trabalho".into(), Identity { account_uuid: Some("acc-a".into()), organization_uuid: Some("org-a".into()), ..Default::default() }),
            ],
        }
    }

    #[test]
    fn report_totals_use_new_tokens() {
        let p = Pricing::default();
        let t0 = 1_700_000_000 - 1_700_000_000 % 86400;
        let mut evs = vec![ev("a", "x", t0, 90), ev("a", "x", t0 + 60, 90), ev("a", "z", t0 + 86400 * 2, 190)];
        // Muita leitura de cache: não pode inflar o número principal.
        evs[0].tokens.cache_read = 1_000_000;
        let r = report(&evs, vec![], Granularity::Day, &p, t0 + 86400 * 3, (Some(t0), Some(t0 + 86400 * 3)), &[], &ids());
        assert_eq!(r.total.tokens.new_tokens(), 400);
        assert_eq!(r.total.new_tokens, 400);
        assert_eq!(r.total.processed, 1_000_400);
        assert_eq!(r.total.requests, 3);
        assert_eq!(r.averages.active_days, 2);
        assert!((r.averages.per_active_day - 200.0).abs() < 1e-9, "média em tokens novos");
        assert_eq!(r.by_project[0].0, "x");
        assert_eq!(r.heatmap.iter().flatten().sum::<u64>(), 400);
        assert_eq!(r.primary_metric, "new_tokens");
        assert_eq!(r.attribution.declared_ratio, 0.0, "nada declarado neste conjunto");
        assert_eq!(r.attribution.guessed_requests, 3);
    }

    /// O dono declarado manda: o uso vai para a conta da identidade, não para a da pasta.
    #[test]
    fn declared_owner_wins_over_folder_rule() {
        let mut cfg = Config::default();
        cfg.add_account("trabalho", None, None, None).unwrap();
        cfg.add_rule(r"C:\Trabalho", "trabalho").unwrap();
        let ids = ids();

        // Conversa rodada pela conta pessoal dentro de uma pasta da Trabalho.
        let acct = owner_account(&cfg, &ids, "acc-p", "org-p", Via::Owner, Some(r"C:\Trabalho\P"), "trabalho");
        assert_eq!(acct, "pessoal", "antes isso era jogado fora ou contado como trabalho");

        // Fronteira de organização no meio da conversa: conta para a outra.
        let acct = owner_account(&cfg, &ids, "", "org-a", Via::Org, Some(r"C:\Outro"), "pessoal");
        assert_eq!(acct, "trabalho");

        // Sem nada declarado: vale a regra de pasta (e só esses mudam se a regra mudar).
        assert_eq!(owner_account(&cfg, &ids, "", "", Via::Folder, Some(r"C:\Trabalho\P"), "pessoal"), "trabalho");
        assert_eq!(owner_account(&cfg, &ids, "", "", Via::Folder, Some(r"C:\Outro"), "trabalho"), "pessoal");

        // Identidade declarada que não é de nenhuma conta configurada: não desaparece.
        assert_eq!(owner_account(&cfg, &ids, "acc-x", "org-x", Via::Owner, Some(r"C:\Outro"), "trabalho"), "pessoal");
    }

    #[test]
    fn cost_view_prefers_official() {
        let by_session = vec![
            ("cheia".to_string(), Sum { cost_usd: 9.0, ..Default::default() }),
            ("cortada".to_string(), Sum { cost_usd: 2.0, ..Default::default() }),
            ("sem-dado".to_string(), Sum { cost_usd: 1.0, ..Default::default() }),
        ];
        let official = HashMap::from([("cheia".to_string(), (10.0, true)), ("cortada".to_string(), (99.0, false))]);
        let v = cost_view(&by_session, &official);
        assert_eq!((v.official_usd, v.estimated_usd, v.total_usd), (10.0, 3.0, 13.0));
        assert_eq!(v.source, CostSource::Mixed);
        assert_eq!((v.sessions_official, v.sessions_estimated), (1, 2));
        assert_eq!(cost_view(&[], &HashMap::new()).source, CostSource::Estimated);
    }
}
