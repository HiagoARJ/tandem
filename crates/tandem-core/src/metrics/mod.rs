//! Métricas de consumo: limites do plano (5h, semanal, créditos) e tokens das transcrições.
//!
//! ## Qual número é "o" número
//! Somar tudo dá um total enorme e enganoso: em 7 dias de uso real, `cache_read` deu 1,17
//! **bilhão** de tokens contra 24 milhões de tokens novos. Leitura de cache é barata e não é
//! o que pesa no plano. Por isso os três números são separados e **o principal é
//! [`Tokens::new_tokens`]**:
//!
//! | Número | O que é | Uso |
//! |---|---|---|
//! | [`Tokens::new_tokens`] | entrada + saída + escrita de cache | **principal**: o que pesa |
//! | [`Tokens::cache_read`] | contexto relido do cache | contexto, não custo |
//! | [`Tokens::processed`] | tudo que a API processou | curiosidade / comparação |

pub mod aggregate;
pub mod attribution;
pub mod diagnose;
pub mod indexer;
pub mod limits;
pub mod pricing;
pub mod reconcile;

use attribution::Via;
use serde::{Deserialize, Serialize};
use std::ops::AddAssign;

/// Uma chamada à API (mensagem do assistente), já deduplicada e com o dono resolvido.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UsageEvent {
    /// Conta do Tandem a quem o uso é atribuído: identidade declarada na transcrição ou,
    /// na falta dela, a regra de pasta. É o que entra nos totais por conta.
    pub account: String,
    /// Pasta de conta de onde a transcrição foi lida. Pode ser diferente de `account`
    /// (histórico copiado), e serve para diagnóstico.
    pub source_account: String,
    /// `accountUuid` do dono declarado (vazio quando a transcrição não disse).
    pub owner_acct: String,
    /// `organizationUuid` do dono declarado (vazio quando a transcrição não disse).
    pub owner_org: String,
    /// Como o dono foi decidido. `folder` = estimativa.
    pub via: Via,
    pub session: Option<String>,
    pub cwd: Option<String>,
    pub model: Option<String>,
    /// Unix (segundos, UTC).
    pub ts: i64,
    pub tokens: Tokens,
    pub web_search: u64,
    pub web_fetch: u64,
    pub sidechain: bool,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq)]
pub struct Tokens {
    pub input: u64,
    pub output: u64,
    /// Parte de `output` gasta em thinking.
    pub thinking: u64,
    pub cache_write_5m: u64,
    pub cache_write_1h: u64,
    pub cache_read: u64,
}

impl Tokens {
    pub fn cache_write(&self) -> u64 {
        self.cache_write_5m + self.cache_write_1h
    }

    /// **Tokens novos**: entrada + saída + escrita de cache. É o que de fato pesa no plano
    /// (leitura de cache não entra). Número principal de todos os relatórios.
    pub fn new_tokens(&self) -> u64 {
        self.input + self.output + self.cache_write()
    }

    /// Tudo que a API processou, inclusive o que foi relido do cache.
    pub fn processed(&self) -> u64 {
        self.new_tokens() + self.cache_read
    }

    /// Mesmo que [`Tokens::processed`]. Mantido porque já havia consumidor deste nome.
    /// Prefira `new_tokens()` para "quanto isso pesa" e `processed()` para "quanto passou".
    pub fn total(&self) -> u64 {
        self.processed()
    }

    /// Nome antigo de [`Tokens::new_tokens`].
    pub fn non_cached(&self) -> u64 {
        self.new_tokens()
    }

    pub fn cache_hit_ratio(&self) -> f64 {
        let denom = self.input + self.cache_read + self.cache_write();
        if denom == 0 {
            0.0
        } else {
            self.cache_read as f64 / denom as f64
        }
    }
}

impl AddAssign for Tokens {
    fn add_assign(&mut self, o: Self) {
        self.input += o.input;
        self.output += o.output;
        self.thinking += o.thinking;
        self.cache_write_5m += o.cache_write_5m;
        self.cache_write_1h += o.cache_write_1h;
        self.cache_read += o.cache_read;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn honest_numbers() {
        let t = Tokens { input: 10, output: 20, thinking: 5, cache_write_5m: 1, cache_write_1h: 2, cache_read: 1000 };
        assert_eq!(t.new_tokens(), 33, "entrada + saída + escrita de cache");
        assert_eq!(t.processed(), 1033);
        assert_eq!(t.total(), t.processed(), "nome antigo preservado");
        assert_eq!(t.non_cached(), t.new_tokens());
        // O total processado é 31x o que pesa: é por isso que o principal é new_tokens.
        assert!(t.processed() > 30 * t.new_tokens());
    }
}
