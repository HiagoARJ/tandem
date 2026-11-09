//! **Reconciliação plano × tokens**: quanto de plano cada milhão de tokens consome.
//!
//! A pergunta que interessa ("este projeto comeu quantos % da minha semana?") não dá para
//! responder com tokens, porque o plano não é medido em tokens. Mas dá para **estimar** a
//! taxa de conversão, cruzando duas coisas que o Relay já tem:
//!
//! - **o quanto a janela andou** — a diferença de `utilization` entre duas medições da
//!   mesma janela (`limit_snapshots`), e as janelas que **bateram 100%** (`limit_hits`,
//!   das mensagens "You've hit your 5-hour limit" das transcrições);
//! - **os tokens do mesmo intervalo**, por modelo.
//!
//! Com vários intervalos monta-se um sistema `Δ% = Σ_modelo taxa_modelo × Mtok_modelo` e
//! resolve-se por mínimos quadrados **não negativos** (taxa negativa não existe). O
//! resultado vem com `r²`, erro médio e um nível de confiança — e quando os dados não dão
//! confiança, a resposta é dizer isso, não inventar número.
//!
//! ## Limites conhecidos
//! - a janela também é consumida por uso **fora** do Claude Code (claude.ai, outros apps),
//!   e isso aparece como erro do ajuste;
//! - um `resets_at` só identifica a janela de uma conta; uso de outra identidade na mesma
//!   janela não entra;
//! - modelos pouco usados ficam com taxa mal determinada (aparecem com `samples` baixo).

use super::aggregate::{load_events_with, Filter};
use super::attribution::Identities;
use super::{Tokens, UsageEvent};
use crate::config::Config;
use crate::store::Store;
use anyhow::Result;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};

/// Quanto confiar na estimativa.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    None,
    Low,
    Medium,
    High,
}

impl Confidence {
    pub fn label(self) -> &'static str {
        match self {
            Confidence::None => "sem confiança",
            Confidence::Low => "baixa",
            Confidence::Medium => "média",
            Confidence::High => "alta",
        }
    }
}

/// Taxa estimada de um modelo: % da janela por milhão de tokens novos.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelRate {
    pub model: String,
    pub percent_per_mtok: f64,
    /// Em quantos intervalos este modelo apareceu.
    pub samples: usize,
    /// Milhões de tokens novos deste modelo no conjunto usado para estimar.
    pub mtok: f64,
}

/// Um intervalo usado no ajuste.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Sample {
    pub from: i64,
    pub to: i64,
    /// Quanto a janela andou (pontos percentuais).
    pub percent: f64,
    /// `snapshots` (duas medições) ou `hit` (janela que bateu 100%).
    pub from_source: String,
    pub new_tokens: u64,
    /// Previsto pelo modelo ajustado (para ver o resíduo).
    pub predicted: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Reconciliation {
    pub account: String,
    pub kind: String,
    /// Horas da janela (5 ou 168).
    pub window_hours: f64,
    pub rates: Vec<ModelRate>,
    /// Taxa única (%/Mtok) ignorando a diferença entre modelos.
    pub overall_percent_per_mtok: Option<f64>,
    /// Faixa observada da taxa única: a menor e a maior taxa implícita entre os intervalos.
    /// É a margem honesta — nos dados reais ela chega a variar 3x.
    pub overall_low: Option<f64>,
    pub overall_high: Option<f64>,
    pub samples: Vec<Sample>,
    pub r2: f64,
    /// Qualidade do ajuste medida pelo erro relativo (1 = perfeito, 0 = inútil). Vale mais
    /// que o `r²` aqui: quando todos os intervalos são de janela estourada, todo `y` é 100 e
    /// o `r²` fica zero por construção, sem querer dizer que o ajuste é ruim.
    pub fit_quality: f64,
    /// Janelas descartadas por aparecerem em mais de uma conta (na época em que as duas
    /// contas dividiam a credencial global, a mesma janela de 5h era das duas).
    pub ambiguous_windows: usize,
    /// Erro médio absoluto, em pontos percentuais.
    pub mean_abs_error: f64,
    pub confidence: Confidence,
    /// Explicação em português do que foi (ou não) possível concluir.
    pub note: String,
}

impl Reconciliation {
    fn empty(account: &str, kind: &str, note: &str) -> Self {
        Self {
            account: account.into(),
            kind: kind.into(),
            window_hours: super::limits::kind_info(kind).2,
            rates: vec![],
            overall_percent_per_mtok: None,
            overall_low: None,
            overall_high: None,
            samples: vec![],
            r2: 0.0,
            fit_quality: 0.0,
            ambiguous_windows: 0,
            mean_abs_error: 0.0,
            confidence: Confidence::None,
            note: note.into(),
        }
    }

    /// Estimativa de quanto um conjunto de eventos consumiu da janela, em pontos
    /// percentuais, com margem. `None` quando não há confiança para afirmar nada.
    pub fn share_of(&self, events: &[UsageEvent]) -> Option<(f64, f64)> {
        if self.confidence == Confidence::None {
            return None;
        }
        let mut by_model: HashMap<String, Tokens> = HashMap::new();
        for e in events {
            *by_model.entry(model_family(e.model.as_deref().unwrap_or("?"))).or_default() += e.tokens;
        }
        let fallback = self.overall_percent_per_mtok.unwrap_or(0.0);
        let mut pct = 0.0;
        for (m, t) in &by_model {
            let rate = self.rates.iter().find(|r| r.model == *m).map(|r| r.percent_per_mtok).unwrap_or(fallback);
            pct += rate * t.new_tokens() as f64 / 1_000_000.0;
        }
        // Margem: a faixa de taxas realmente observada (não o erro do ajuste), com piso de
        // 20% — é estimativa, e dizer uma margem pequena demais seria mentir.
        let total_mtok: f64 = by_model.values().map(|t| t.new_tokens() as f64 / 1_000_000.0).sum();
        // Com menos de 3 intervalos a faixa observada não diz nada: usa ±50%.
        let floor = if self.samples.len() < 3 { 0.5 } else { 0.2 };
        let rel = match (self.overall_low, self.overall_high, self.overall_percent_per_mtok) {
            (Some(lo), Some(hi), Some(mid)) if mid > 0.0 && total_mtok > 0.0 => (((hi - lo) / 2.0) / mid).clamp(floor, 2.0),
            _ => floor.max(0.3),
        };
        Some((pct, pct * rel))
    }
}

/// Nome do modelo sem sufixos que não mudam o preço (`[1m]`, data de build).
pub fn model_family(model: &str) -> String {
    let m = model.to_lowercase();
    let m = m.split('[').next().unwrap_or(&m).to_string();
    // "claude-opus-4-1-20250805" -> "claude-opus-4-1"
    match m.rsplit_once('-') {
        Some((head, tail)) if tail.len() == 8 && tail.chars().all(|c| c.is_ascii_digit()) => head.to_string(),
        _ => m,
    }
}

/// Intervalos observados de uma janela, antes de cruzar com os tokens.
/// Devolve `(intervalos, janelas descartadas por ambiguidade)`.
fn windows_observed(store: &Store, cfg: &Config, account: &str, kind: &str) -> Result<(Vec<(i64, i64, f64, String)>, usize)> {
    let mut out = vec![];
    let mut ambiguous = 0usize;
    // 1) Pares de medições consecutivas da mesma janela (mesmo `resets_at`).
    let mut st = store.conn.prepare(
        "SELECT resets_at, fetched_ms, percent FROM limit_snapshots
         WHERE account=?1 AND kind=?2 AND resets_at IS NOT NULL ORDER BY resets_at, fetched_ms",
    )?;
    let rows: Vec<(String, i64, f64)> =
        st.query_map(params![account, kind], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
    let mut by_window: BTreeMap<String, Vec<(i64, f64)>> = BTreeMap::new();
    for (reset, ms, pct) in rows {
        by_window.entry(reset).or_default().push((ms, pct));
    }
    for pts in by_window.values() {
        for w in pts.windows(2) {
            let (t0, p0) = w[0];
            let (t1, p1) = w[1];
            if p1 > p0 && t1 > t0 {
                out.push((t0 / 1000, t1 / 1000, p1 - p0, "snapshots".into()));
            }
        }
    }
    // 2) Janelas que bateram 100%: do início da janela até a mensagem de limite.
    let hours = super::limits::kind_info(kind).2;
    let span = (hours * 3600.0) as i64;
    // `own_org` vazio = a transcrição não disse de quem era a janela.
    let mut st = store.conn.prepare("SELECT resets_at, ts, own_acct, own_org, account FROM limit_hits WHERE kind=?1 ORDER BY resets_at, ts")?;
    let hits: Vec<(i64, i64, String, String, String)> = st
        .query_map(params![kind], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let ids = Identities::load(cfg);
    let owner_of = |acct: &str, org: &str, folder: &str| -> String {
        ids.account_of(acct, org).map(String::from).unwrap_or_else(|| folder.to_string())
    };
    // Agrupa por janela (o mesmo reset pode ter sido visto em várias transcrições).
    let mut by_reset: BTreeMap<i64, (i64, std::collections::BTreeSet<String>)> = BTreeMap::new();
    for (reset, ts, acct, org, folder) in hits {
        let slot = by_reset
            .iter()
            .find(|(r, _)| (**r - reset).abs() <= 120)
            .map(|(r, _)| *r)
            .unwrap_or(reset);
        let e = by_reset.entry(slot).or_insert((ts, Default::default()));
        e.0 = e.0.min(ts);
        e.1.insert(owner_of(&acct, &org, &folder));
    }
    for (reset, (ts, owners)) in by_reset {
        // Janela de mais de uma conta: na época da credencial global as duas contas
        // dividiam a mesma janela, então não dá para dizer de quem foi o consumo.
        if owners.len() > 1 {
            ambiguous += 1;
            continue;
        }
        if !owners.contains(account) {
            continue;
        }
        let start = reset - span;
        if ts > start {
            out.push((start, ts, 100.0, "hit".into()));
        }
    }
    out.sort_by_key(|x| x.0);
    Ok((out, ambiguous))
}

/// Mínimos quadrados não negativos por descida coordenada: resolve `A x ≈ y` com `x ≥ 0`.
fn nnls(a: &[Vec<f64>], y: &[f64], cols: usize) -> Vec<f64> {
    let mut x = vec![0.0; cols];
    let col_sq: Vec<f64> = (0..cols).map(|j| a.iter().map(|row| row[j] * row[j]).sum::<f64>()).collect();
    for _ in 0..200 {
        for j in 0..cols {
            if col_sq[j] <= f64::EPSILON {
                x[j] = 0.0;
                continue;
            }
            // Resíduo sem a contribuição da coluna j.
            let num: f64 = a
                .iter()
                .zip(y)
                .map(|(row, yi)| {
                    let other: f64 = (0..cols).filter(|k| *k != j).map(|k| row[k] * x[k]).sum();
                    row[j] * (yi - other)
                })
                .sum();
            x[j] = (num / col_sq[j]).max(0.0);
        }
    }
    x
}

/// Estima a taxa %/Mtok de uma janela (`five_hour` ou `seven_day`) de uma conta.
pub fn reconcile(store: &Store, cfg: &Config, account: &str, kind: &str) -> Result<Reconciliation> {
    let (observed, ambiguous) = windows_observed(store, cfg, account, kind)?;
    if observed.is_empty() {
        let extra = if ambiguous > 0 {
            format!(" {ambiguous} janela(s) foram descartadas por pertencerem a mais de uma conta.")
        } else {
            String::new()
        };
        return Ok(Reconciliation::empty(
            account,
            kind,
            &format!(
                "Sem intervalo medido: não houve duas leituras da mesma janela nem mensagem de limite atingido.{extra} \
                 Use o app aberto (ele grava os `rate_limit_event`) para juntar medições."
            ),
        ));
    }
    let ids = Identities::load(cfg);
    let (lo, hi) = (observed.iter().map(|o| o.0).min().unwrap(), observed.iter().map(|o| o.1).max().unwrap());
    let f = Filter { accounts: Some(vec![account.to_string()]), from: Some(lo), to: Some(hi + 1), ..Default::default() };
    let events = load_events_with(store, cfg, &ids, &f)?;

    // Tokens novos por modelo em cada intervalo.
    let mut models: Vec<String> = vec![];
    let mut rows: Vec<HashMap<String, u64>> = vec![];
    for (from, to, _, _) in &observed {
        let mut m: HashMap<String, u64> = HashMap::new();
        for e in events.iter().filter(|e| e.ts >= *from && e.ts < *to) {
            let fam = model_family(e.model.as_deref().unwrap_or("?"));
            *m.entry(fam.clone()).or_default() += e.tokens.new_tokens();
            if !models.contains(&fam) {
                models.push(fam);
            }
        }
        rows.push(m);
    }
    models.sort();
    // Intervalos sem token nenhum não dizem nada sobre a taxa (a janela andou por outra via).
    let used: Vec<usize> = (0..observed.len()).filter(|i| rows[*i].values().sum::<u64>() > 0).collect();
    if used.is_empty() {
        return Ok(Reconciliation::empty(
            account,
            kind,
            "A janela andou, mas sem nenhum token indexado no mesmo intervalo: provavelmente o uso veio de fora do Claude Code.",
        ));
    }
    let a: Vec<Vec<f64>> =
        used.iter().map(|i| models.iter().map(|m| rows[*i].get(m).copied().unwrap_or(0) as f64 / 1_000_000.0).collect()).collect();
    let y: Vec<f64> = used.iter().map(|i| observed[*i].2).collect();
    let x = nnls(&a, &y, models.len());

    let pred: Vec<f64> = a.iter().map(|row| row.iter().zip(&x).map(|(c, v)| c * v).sum()).collect();
    let mean = y.iter().sum::<f64>() / y.len() as f64;
    let sse: f64 = y.iter().zip(&pred).map(|(yi, p)| (yi - p).powi(2)).sum();
    let sst: f64 = y.iter().map(|yi| (yi - mean).powi(2)).sum();
    let r2 = if sst > f64::EPSILON { 1.0 - sse / sst } else if sse < 1e-9 { 1.0 } else { 0.0 };
    let mae = y.iter().zip(&pred).map(|(yi, p)| (yi - p).abs()).sum::<f64>() / y.len() as f64;

    let total_pct: f64 = y.iter().sum();
    let total_mtok: f64 = a.iter().flatten().sum();
    let overall = (total_mtok > 0.0).then(|| total_pct / total_mtok);

    // Taxa implícita de cada intervalo: é daqui que sai a margem honesta.
    let mut implied: Vec<f64> = a
        .iter()
        .zip(&y)
        .filter_map(|(row, yi)| {
            let mtok: f64 = row.iter().sum();
            (mtok > 0.0).then(|| yi / mtok)
        })
        .collect();
    implied.sort_by(f64::total_cmp);
    let (low, high) = (implied.first().copied(), implied.last().copied());

    // Erro relativo do ajuste (0 a 1). Mais útil que o r² quando todo `y` é 100.
    let fit_quality = (1.0 - mae / mean.abs().max(1e-9)).clamp(0.0, 1.0);
    let n = used.len();
    let confidence = match (n, fit_quality) {
        (n, q) if n >= 6 && q >= 0.80 => Confidence::High,
        (n, q) if n >= 4 && q >= 0.60 => Confidence::Medium,
        // Uma janela inteira que bateu 100% com todos os tokens contados já é uma medição:
        // vale como ordem de grandeza, com margem larga (ver `share_of`).
        (n, _) if n >= 1 => Confidence::Low,
        _ => Confidence::None,
    };
    let rates = models
        .iter()
        .enumerate()
        .map(|(j, m)| ModelRate {
            model: m.clone(),
            percent_per_mtok: x[j],
            samples: a.iter().filter(|row| row[j] > 0.0).count(),
            mtok: a.iter().map(|row| row[j]).sum(),
        })
        .collect::<Vec<_>>();
    let spread = match (low, high) {
        (Some(l), Some(h)) if l > 0.0 => format!(" A taxa observada varia de {l:.0} a {h:.0} %/Mtok ({:.1}x).", h / l),
        _ => String::new(),
    };
    let skipped = if ambiguous > 0 { format!(" {ambiguous} janela(s) descartada(s) por serem de mais de uma conta.") } else { String::new() };
    let note = match confidence {
        Confidence::High => format!("{n} intervalos medidos, ajuste {:.0}%.{spread}{skipped}", fit_quality * 100.0),
        Confidence::Medium => {
            format!("{n} intervalos medidos, ajuste {:.0}%: serve de ordem de grandeza, não para fechar conta.{spread}{skipped}", fit_quality * 100.0)
        }
        Confidence::Low => format!(
            "Só {n} intervalo(s) medido(s) e ajuste {:.0}%. Use a taxa única (%/Mtok) como ordem de grandeza e não separe por modelo.{spread}{skipped}",
            fit_quality * 100.0
        ),
        Confidence::None => {
            format!("Só {n} intervalo(s): não dá para estimar.{skipped} Deixe o app aberto para juntar medições de limite.")
        }
    };
    let samples = used
        .iter()
        .enumerate()
        .map(|(i, oi)| Sample {
            from: observed[*oi].0,
            to: observed[*oi].1,
            percent: observed[*oi].2,
            from_source: observed[*oi].3.clone(),
            new_tokens: rows[*oi].values().sum(),
            predicted: pred[i],
        })
        .collect();
    Ok(Reconciliation {
        account: account.into(),
        kind: kind.into(),
        window_hours: super::limits::kind_info(kind).2,
        rates,
        overall_percent_per_mtok: overall,
        overall_low: low,
        overall_high: high,
        samples,
        r2,
        fit_quality,
        ambiguous_windows: ambiguous,
        mean_abs_error: mae,
        confidence,
        note,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::metrics::Tokens;

    fn put_event(store: &Store, ts: i64, model: &str, new_tokens: u64, key: &str) {
        store
            .conn
            .execute(
                "INSERT INTO usage_events(dedup,key,account,file,session,cwd,model,ts,own_acct,own_org,via,
                   input,output,thinking,cache_w5m,cache_w1h,cache_read,web_search,web_fetch,sidechain,score)
                 VALUES ('s',?1,'pessoal','f','s','C:\\p',?2,?3,'','','folder',?4,0,0,0,0,0,0,0,0,0)",
                params![key, model, ts, new_tokens as i64],
            )
            .unwrap();
    }

    fn ev(model: &str, new_tokens: u64) -> UsageEvent {
        UsageEvent {
            account: "pessoal".into(),
            source_account: "pessoal".into(),
            owner_acct: String::new(),
            owner_org: String::new(),
            via: crate::metrics::attribution::Via::Folder,
            session: None,
            cwd: None,
            model: Some(model.into()),
            ts: 0,
            tokens: Tokens { input: new_tokens, ..Default::default() },
            web_search: 0,
            web_fetch: 0,
            sidechain: false,
        }
    }

    #[test]
    fn model_families() {
        assert_eq!(model_family("claude-opus-4-1-20250805"), "claude-opus-4-1");
        assert_eq!(model_family("claude-sonnet-4-6[1m]"), "claude-sonnet-4-6");
        assert_eq!(model_family("claude-opus-5-5"), "claude-opus-5-5");
    }

    #[test]
    fn nnls_recovers_known_rates() {
        // 10%/Mtok para o modelo A, 1%/Mtok para o B.
        let a = vec![vec![1.0, 0.0], vec![0.0, 2.0], vec![0.5, 1.0], vec![2.0, 1.0]];
        let y = vec![10.0, 2.0, 6.0, 21.0];
        let x = nnls(&a, &y, 2);
        assert!((x[0] - 10.0).abs() < 1e-6, "{x:?}");
        assert!((x[1] - 1.0).abs() < 1e-6, "{x:?}");
        // Taxa negativa não existe: o ajuste prende em zero.
        let x = nnls(&[vec![1.0], vec![2.0]], &[-5.0, -10.0], 1);
        assert_eq!(x[0], 0.0);
    }

    /// Caso completo: janelas que bateram 100% + um par de snapshots.
    #[test]
    fn reconciles_from_real_shaped_data() {
        let store = Store::memory().unwrap();
        let cfg = Config::default();
        let span = 5 * 3600;
        // 6 janelas de 5h que bateram 100% com 2 Mtok de opus cada -> 50%/Mtok.
        let base = 1_793_000_000 - 1_793_000_000 % span;
        for i in 0..6 {
            let reset = base + (i + 1) * span;
            let start = reset - span;
            store
                .conn
                .execute("INSERT INTO limit_hits(kind,resets_at,own_acct,own_org,account,ts) VALUES ('five_hour',?1,'','','pessoal',?2)", params![
                    reset,
                    reset - 60
                ])
                .unwrap();
            for k in 0..2 {
                put_event(&store, start + 600 + k * 60, "claude-opus-5-5", 1_000_000, &format!("h{i}-{k}"));
            }
        }
        // Um par de snapshots: 20 pontos com 0,4 Mtok no intervalo.
        let reset = base + 9 * span;
        let (t0, t1) = ((reset - span + 600) * 1000, (reset - span + 4200) * 1000);
        for (ms, pct) in [(t0, 10.0), (t1, 30.0)] {
            store
                .conn
                .execute(
                    "INSERT INTO limit_snapshots(account,fetched_ms,kind,percent,resets_at) VALUES ('pessoal',?1,'five_hour',?2,?3)",
                    params![ms, pct, crate::metrics::limits::unix_to_rfc3339(reset).unwrap()],
                )
                .unwrap();
        }
        put_event(&store, reset - span + 1200, "claude-opus-5-5", 400_000, "snap-1");

        let r = reconcile(&store, &cfg, "pessoal", "five_hour").unwrap();
        assert_eq!(r.samples.len(), 7, "{:#?}", r.samples);
        assert_eq!(r.confidence, Confidence::High, "{}", r.note);
        let opus = r.rates.iter().find(|x| x.model == "claude-opus-5-5").unwrap();
        assert!((opus.percent_per_mtok - 50.0).abs() < 1.0, "{opus:?}");
        assert!(r.r2 > 0.9, "r2 {}", r.r2);

        // 1 Mtok deste projeto ≈ 50% da janela de 5h, com margem.
        let (pct, margin) = r.share_of(&[ev("claude-opus-5-5", 1_000_000)]).unwrap();
        assert!((pct - 50.0).abs() < 1.0, "{pct}");
        assert!(margin > 0.0);
    }

    #[test]
    fn says_so_when_data_is_not_enough() {
        let store = Store::memory().unwrap();
        let cfg = Config::default();
        let r = reconcile(&store, &cfg, "pessoal", "seven_day").unwrap();
        assert_eq!(r.confidence, Confidence::None);
        assert!(r.share_of(&[ev("claude-opus-5-5", 1_000_000)]).is_none());
        assert!(r.note.contains("Sem intervalo medido"), "{}", r.note);

        // Janela andou, mas nenhum token no intervalo: diz que o uso veio de fora.
        store
            .conn
            .execute("INSERT INTO limit_hits(kind,resets_at,own_acct,own_org,account,ts) VALUES ('five_hour',18000,'','','pessoal',17000)", [])
            .unwrap();
        let r = reconcile(&store, &cfg, "pessoal", "five_hour").unwrap();
        assert_eq!(r.confidence, Confidence::None);
        assert!(r.note.contains("fora do Claude Code"), "{}", r.note);
    }
}
