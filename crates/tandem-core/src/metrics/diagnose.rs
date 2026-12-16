//! Conferência: o somatório dos eventos indexados **contra** o `cost-state` que o próprio
//! CLI grava na conversa. É o jeito de saber se a contagem do Tandem está certa, em vez de
//! acreditar nela.
//!
//! ## O que os dados reais mostraram (192 + 126 conversas, 1,9 GB)
//! As duas contagens **não** são a mesma coisa, e a diferença tem padrão:
//!
//! | Campo | Como se comportam |
//! |---|---|
//! | `cache_read` | batem dentro de ~2% quando o `cost-state` está completo |
//! | escrita de cache | o `cost-state` fica **abaixo** da soma linha a linha |
//! | saída | o `cost-state` fica **acima** da soma do arquivo principal (inclui subagente) |
//!
//! Motivos conhecidos: o `cost-state` é um **acumulador** que o CLI grava de vez em quando
//! (numa conversa ainda aberta ele está parado num instante anterior), e ele agrega por
//! conversa, inclusive os subagentes. Já cada linha `assistant` traz o `usage` **da própria
//! chamada**, direto da API.
//!
//! Por isso o Tandem usa **a soma dos eventos** como número de tokens (é a contagem da API,
//! chamada por chamada) e o `cost-state` como (a) conferência e (b) custo oficial em dólar,
//! e só quando ele cobre a conversa inteira — o que é checado pelo `cache_read`.

use super::attribution::{Identities, Via};
use super::reconcile::model_family;
use super::{Tokens, UsageEvent};
use crate::config::Config;
use crate::metrics::aggregate::COST_STATE_TOLERANCE;
use crate::metrics::pricing::Pricing;
use crate::store::Store;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Diferença por família de modelo dentro de uma conversa.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelDiff {
    pub model: String,
    pub official: Tokens,
    pub indexed: Tokens,
    pub diff_new_tokens: i64,
}

/// Comparação de uma conversa.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionCheck {
    pub session: String,
    /// Conta dona (resolvida pela atribuição nova).
    pub account: String,
    pub cwd: Option<String>,
    pub via: String,
    pub official: Tokens,
    pub indexed: Tokens,
    pub official_usd: f64,
    pub estimated_usd: f64,
    /// Indexado − oficial, em tokens novos (positivo = contamos a mais).
    pub diff_new_tokens: i64,
    /// `diff_new_tokens` ÷ oficial.
    pub diff_ratio: f64,
    /// Diferença relativa do `cache_read` — é o campo que bate quando o `cost-state` está
    /// completo, então serve de teste de cobertura.
    pub cache_read_ratio: f64,
    /// O `cost-state` cobre a conversa inteira (`cache_read` dentro da tolerância).
    pub complete: bool,
    pub requests: u64,
    pub models: Vec<ModelDiff>,
    /// Dentro da tolerância de tokens novos.
    pub ok: bool,
}

/// Resultado geral da conferência.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Diagnosis {
    /// Conversas com `cost-state` para comparar.
    pub checked: usize,
    /// Conversas indexadas sem `cost-state` (nada a comparar).
    pub without_official: usize,
    /// Conversas em que o `cost-state` cobre tudo (dá para usar o custo oficial).
    pub complete: usize,
    /// Conversas em que o `cost-state` parou antes do fim (acumulador desatualizado).
    pub partial: usize,
    pub ok: usize,
    pub diverging: usize,
    pub official_new_tokens: u64,
    pub indexed_new_tokens: u64,
    pub official_cache_read: u64,
    pub indexed_cache_read: u64,
    pub official_usd: f64,
    pub estimated_usd: f64,
    /// Diferença do total de tokens novos (indexado − oficial) ÷ oficial.
    pub total_diff_ratio: f64,
    /// Mesma coisa para `cache_read`, só nas conversas completas: é o número que precisa
    /// ficar perto de zero para a contagem estar certa.
    pub cache_read_diff_ratio: f64,
    /// Explicação do que os números querem dizer.
    pub note: String,
    /// As piores divergências primeiro (entre as conversas completas).
    pub worst: Vec<SessionCheck>,
}

fn tokens_from_row(input: i64, output: i64, thinking: i64, read: i64, w5: i64, w1: i64) -> Tokens {
    Tokens {
        input: input.max(0) as u64,
        output: output.max(0) as u64,
        thinking: thinking.max(0) as u64,
        cache_write_5m: w5.max(0) as u64,
        cache_write_1h: w1.max(0) as u64,
        cache_read: read.max(0) as u64,
    }
}

fn ratio(indexed: u64, official: u64) -> f64 {
    if official == 0 {
        if indexed == 0 {
            0.0
        } else {
            1.0
        }
    } else {
        (indexed as i64 - official as i64) as f64 / official as f64
    }
}

/// Compara todas as conversas que têm `cost-state`. `tolerance` é a diferença relativa
/// aceita em tokens novos (ex.: 0.01 = 1%).
pub fn run(store: &Store, cfg: &Config, tolerance: f64, worst_n: usize) -> Result<Diagnosis> {
    let ids = Identities::load(cfg);
    let pricing = Pricing::load();

    // Oficial: cost-state por conversa e família de modelo.
    let mut official: HashMap<String, HashMap<String, (Tokens, f64)>> = HashMap::new();
    let mut session_usd: HashMap<String, f64> = HashMap::new();
    let mut st = store
        .conn
        .prepare("SELECT session, model, input, output, thinking, cache_read, cache_w5m, cache_w1h, cost_usd, session_usd FROM session_costs")?;
    for row in st.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)?,
            r.get::<_, i64>(3)?,
            r.get::<_, i64>(4)?,
            r.get::<_, i64>(5)?,
            r.get::<_, i64>(6)?,
            r.get::<_, i64>(7)?,
            r.get::<_, f64>(8)?,
            r.get::<_, f64>(9)?,
        ))
    })? {
        let (s, m, i, o, th, rd, w5, w1, usd, total) = row?;
        let e = official.entry(s.clone()).or_default().entry(model_family(&m)).or_insert((Tokens::default(), 0.0));
        e.0 += tokens_from_row(i, o, th, rd, w5, w1);
        e.1 += usd;
        // O `session_usd` (`totalCostUSD`) é o mesmo em todas as linhas da conversa.
        session_usd.insert(s, total);
    }

    // Indexado: soma dos eventos por conversa e família de modelo (com o dono resolvido).
    let mut indexed: HashMap<String, HashMap<String, Tokens>> = HashMap::new();
    let mut meta: HashMap<String, (String, Option<String>, String, u64, f64)> = HashMap::new();
    let mut st = store.conn.prepare(
        "SELECT session, model, account, cwd, own_acct, own_org, via, input, output, thinking, cache_w5m, cache_w1h, cache_read
         FROM usage_events WHERE session IS NOT NULL",
    )?;
    for row in st.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            r.get::<_, Option<String>>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, Option<String>>(3)?,
            r.get::<_, String>(4)?,
            r.get::<_, String>(5)?,
            r.get::<_, String>(6)?,
            r.get::<_, i64>(7)?,
            r.get::<_, i64>(8)?,
            r.get::<_, i64>(9)?,
            r.get::<_, i64>(10)?,
            r.get::<_, i64>(11)?,
            r.get::<_, i64>(12)?,
        ))
    })? {
        let (s, model, source, cwd, acct, org, via, i, o, th, w5, w1, rd) = row?;
        let t = tokens_from_row(i, o, th, rd, w5, w1);
        let model = model.unwrap_or_else(|| "?".into());
        *indexed.entry(s.clone()).or_default().entry(model_family(&model)).or_default() += t;
        let via_e = Via::parse(&via);
        let account = if via_e.declared() {
            ids.account_of(&acct, &org).map(String::from).unwrap_or_else(|| source.clone())
        } else {
            cwd.as_deref().map(|c| cfg.account_for(c).id.clone()).unwrap_or(source.clone())
        };
        let cost = pricing.cost(Some(&model), &t).unwrap_or(0.0);
        let e = meta.entry(s).or_insert((account, cwd, via, 0, 0.0));
        e.3 += 1;
        e.4 += cost;
    }

    let mut d = Diagnosis::default();
    let mut checks = vec![];
    for (session, idx_models) in &indexed {
        let Some(off_models) = official.get(session) else {
            d.without_official += 1;
            continue;
        };
        let (account, cwd, via, requests, estimated_usd) = meta.get(session).cloned().unwrap_or_default();
        let mut off_total = Tokens::default();
        let mut idx_total = Tokens::default();
        let mut models = vec![];
        let names: std::collections::BTreeSet<&String> = off_models.keys().chain(idx_models.keys()).collect();
        for m in names {
            let (o, _) = off_models.get(m).cloned().unwrap_or_default();
            let i = idx_models.get(m).copied().unwrap_or_default();
            off_total += o;
            idx_total += i;
            models.push(ModelDiff { model: m.clone(), official: o, indexed: i, diff_new_tokens: i.new_tokens() as i64 - o.new_tokens() as i64 });
        }
        let diff = idx_total.new_tokens() as i64 - off_total.new_tokens() as i64;
        let cache_ratio = ratio(idx_total.cache_read, off_total.cache_read);
        let complete = cache_ratio.abs() <= COST_STATE_TOLERANCE;
        let ok = ratio(idx_total.new_tokens(), off_total.new_tokens()).abs() <= tolerance;
        d.checked += 1;
        if complete {
            d.complete += 1;
            d.official_new_tokens += off_total.new_tokens();
            d.indexed_new_tokens += idx_total.new_tokens();
            d.official_cache_read += off_total.cache_read;
            d.indexed_cache_read += idx_total.cache_read;
            d.official_usd += session_usd.get(session).copied().unwrap_or(0.0);
            d.estimated_usd += estimated_usd;
            if ok {
                d.ok += 1;
            } else {
                d.diverging += 1;
            }
        } else {
            d.partial += 1;
        }
        checks.push(SessionCheck {
            session: session.clone(),
            account,
            cwd,
            via,
            official: off_total,
            indexed: idx_total,
            official_usd: session_usd.get(session).copied().unwrap_or(0.0),
            estimated_usd,
            diff_new_tokens: diff,
            diff_ratio: ratio(idx_total.new_tokens(), off_total.new_tokens()),
            cache_read_ratio: cache_ratio,
            complete,
            requests,
            models,
            ok,
        });
    }
    d.total_diff_ratio = ratio(d.indexed_new_tokens, d.official_new_tokens);
    d.cache_read_diff_ratio = ratio(d.indexed_cache_read, d.official_cache_read);
    d.note = format!(
        "Comparação feita só nas {} conversa(s) em que o `cost-state` cobre tudo (as outras {} ainda estavam \
         sendo gravadas). Nelas, a leitura de cache — o campo em que as duas contagens coincidem — difere {:+.2}%. \
         A diferença em tokens novos ({:+.2}%) vem de o `cost-state` ser um acumulador do CLI, enquanto o Tandem \
         soma o `usage` de cada chamada, que é a contagem da própria API.",
        d.complete,
        d.partial,
        d.cache_read_diff_ratio * 100.0,
        d.total_diff_ratio * 100.0
    );
    // Lista só o que dá para comparar de verdade (conversa coberta pelo cost-state).
    checks.retain(|c| c.complete);
    checks.sort_by(|a, b| b.diff_ratio.abs().total_cmp(&a.diff_ratio.abs()).then(b.diff_new_tokens.abs().cmp(&a.diff_new_tokens.abs())));
    checks.truncate(worst_n);
    d.worst = checks;
    Ok(d)
}

/// Soma de eventos de uma conversa (atalho para testes e para a CLI).
pub fn sum_events(events: &[UsageEvent]) -> Tokens {
    let mut t = Tokens::default();
    for e in events {
        t += e.tokens;
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::params;

    fn put_event(store: &Store, session: &str, model: &str, key: &str, input: i64, output: i64, read: i64) {
        store
            .conn
            .execute(
                "INSERT INTO usage_events(dedup,key,account,file,session,cwd,model,ts,own_acct,own_org,via,
                   input,output,thinking,cache_w5m,cache_w1h,cache_read,web_search,web_fetch,sidechain,score)
                 VALUES (?1,?2,'pessoal','f',?3,'C:\\p',?4,100,'','','folder',?5,?6,0,0,0,?7,0,0,0,0)",
                params![session, key, session, model, input, output, read],
            )
            .unwrap();
    }

    fn put_cost(store: &Store, session: &str, model: &str, input: i64, output: i64, read: i64, usd: f64) {
        store
            .conn
            .execute(
                "INSERT INTO session_costs(session,model,account,ts,input,output,thinking,cache_read,cache_w5m,cache_w1h,
                   cache_create,web_search,cost_usd,session_usd)
                 VALUES (?1,?2,'pessoal',1,?3,?4,0,?5,0,0,0,0,?6,?6)",
                params![session, model, input, output, read, usd],
            )
            .unwrap();
    }

    #[test]
    fn finds_divergence_and_agreement() {
        let store = Store::memory().unwrap();
        let cfg = Config::default();
        // Confere: 2 eventos somam exatamente o cost-state.
        put_event(&store, "ok", "claude-opus-5-5", "k1", 10, 20, 1000);
        put_event(&store, "ok", "claude-opus-5-5", "k2", 5, 5, 500);
        put_cost(&store, "ok", "claude-opus-5-5", 15, 25, 1500, 1.0);
        // Divergente, mas com a leitura de cache igual: o cost-state cobre a conversa.
        put_event(&store, "ruim", "claude-opus-5-5", "k3", 10, 10, 1000);
        put_cost(&store, "ruim", "claude-opus-5-5", 100, 100, 1000, 2.0);
        // cost-state parado num instante anterior (leitura de cache muito menor): não compara.
        put_event(&store, "aberta", "claude-opus-5-5", "k4", 10, 10, 10_000);
        put_cost(&store, "aberta", "claude-opus-5-5", 5, 5, 100, 0.5);
        // Sem cost-state: nada a comparar.
        put_event(&store, "sem", "claude-opus-5-5", "k5", 1, 1, 0);

        let d = run(&store, &cfg, 0.01, 10).unwrap();
        assert_eq!((d.checked, d.without_official), (3, 1));
        assert_eq!((d.complete, d.partial), (2, 1));
        assert_eq!((d.ok, d.diverging), (1, 1));
        assert_eq!(d.official_new_tokens, 40 + 200);
        assert_eq!(d.indexed_new_tokens, 40 + 20);
        assert_eq!(d.official_cache_read, 1500 + 1000);
        assert_eq!(d.cache_read_diff_ratio, 0.0, "a leitura de cache bate nas conversas completas");
        assert_eq!(d.worst.len(), 2, "só as completas entram na lista");
        assert_eq!(d.worst[0].session, "ruim");
        assert!((d.worst[0].diff_ratio + 0.9).abs() < 1e-9);
        assert!(d.worst.iter().find(|c| c.session == "ok").is_some_and(|c| c.ok && c.diff_new_tokens == 0));
        assert_eq!(d.official_usd, 3.0, "a conversa ainda aberta não entra no custo oficial");
        assert!(d.note.contains("leitura de cache"));
    }

    /// Modelos com sufixo (`[1m]`, data) são a mesma família: não podem virar divergência falsa.
    #[test]
    fn model_suffixes_do_not_create_fake_diffs() {
        let store = Store::memory().unwrap();
        let cfg = Config::default();
        put_event(&store, "s", "claude-opus-5[1m]", "k1", 10, 10, 100);
        put_cost(&store, "s", "claude-opus-5", 10, 10, 100, 1.0);
        let d = run(&store, &cfg, 0.01, 5).unwrap();
        assert_eq!((d.complete, d.ok, d.diverging), (1, 1, 0));
        assert_eq!(d.worst[0].models.len(), 1);
        assert_eq!(d.worst[0].models[0].diff_new_tokens, 0);
    }
}
