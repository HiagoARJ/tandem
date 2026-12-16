//! Custo equivalente em API (US$/MTok). Só referência: assinatura não cobra por token.
//! Sobrescrevível em `%APPDATA%\Tandem\pricing.toml` (`[models."claude-opus-5-5"] input = 4.0 ...`).

use super::Tokens;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct Price {
    pub input: f64,
    pub output: f64,
    #[serde(default)]
    pub cache_write_5m: Option<f64>,
    #[serde(default)]
    pub cache_write_1h: Option<f64>,
    #[serde(default)]
    pub cache_read: Option<f64>,
}

impl Price {
    const fn new(input: f64, output: f64, read: Option<f64>) -> Self {
        Self { input, output, cache_write_5m: None, cache_write_1h: None, cache_read: read }
    }
    pub fn w5m(&self) -> f64 {
        self.cache_write_5m.unwrap_or(self.input * 1.25)
    }
    pub fn w1h(&self) -> f64 {
        self.cache_write_1h.unwrap_or(self.input * 2.0)
    }
    pub fn read(&self) -> f64 {
        self.cache_read.unwrap_or(self.input * 0.1)
    }
    pub fn cost(&self, t: &Tokens) -> f64 {
        (t.input as f64 * self.input
            + t.output as f64 * self.output
            + t.cache_write_5m as f64 * self.w5m()
            + t.cache_write_1h as f64 * self.w1h()
            + t.cache_read as f64 * self.read())
            / 1_000_000.0
    }
}

/// Tabela embutida (preços de primeira parte, cache de 2026-10). Chave = prefixo do id do modelo.
fn builtin() -> BTreeMap<String, Price> {
    [
        ("claude-fable-5-1", Price::new(10.0, 50.0, Some(0.25))),
        ("claude-mythos-5-1", Price::new(10.0, 50.0, Some(0.25))),
        ("claude-fable-5", Price::new(10.0, 50.0, None)),
        ("claude-opus-5-5", Price::new(4.0, 20.0, Some(0.20))),
        ("claude-opus-5", Price::new(5.0, 25.0, None)),
        ("claude-opus-4-8", Price::new(5.0, 25.0, None)),
        ("claude-opus-4-7", Price::new(5.0, 25.0, None)),
        ("claude-opus-4-6", Price::new(5.0, 25.0, None)),
        ("claude-opus-4-5", Price::new(5.0, 25.0, None)),
        ("claude-opus-4", Price::new(15.0, 75.0, None)),
        ("claude-sonnet-5-5", Price::new(2.0, 10.0, Some(0.20))),
        ("claude-sonnet-5", Price::new(2.0, 10.0, None)),
        ("claude-sonnet-4", Price::new(3.0, 15.0, None)),
        ("claude-haiku-5-5", Price::new(0.10, 0.50, None)),
        ("claude-haiku-4-5", Price::new(1.0, 5.0, None)),
        ("claude-3-5-haiku", Price::new(0.8, 4.0, None)),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v))
    .collect()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pricing {
    pub models: BTreeMap<String, Price>,
}

#[derive(Deserialize)]
struct PricingFile {
    #[serde(default)]
    models: BTreeMap<String, Price>,
}

impl Default for Pricing {
    fn default() -> Self {
        Self { models: builtin() }
    }
}

impl Pricing {
    /// Tabela embutida + overrides do `pricing.toml`, se existir.
    pub fn load() -> Self {
        let mut p = Self::default();
        let f = crate::config::app_dir().join("pricing.toml");
        if let Ok(s) = std::fs::read_to_string(&f) {
            match toml::from_str::<PricingFile>(&s) {
                Ok(o) => p.models.extend(o.models),
                Err(e) => eprintln!("aviso: {} inválido: {e}", f.display()),
            }
        }
        p
    }

    /// Prefixo mais longo que casa (ignora sufixos como data ou `[1m]`).
    pub fn price_for(&self, model: &str) -> Option<&Price> {
        let m = model.to_lowercase();
        self.models.iter().filter(|(k, _)| m.starts_with(k.as_str())).max_by_key(|(k, _)| k.len()).map(|(_, v)| v)
    }

    pub fn cost(&self, model: Option<&str>, t: &Tokens) -> Option<f64> {
        Some(self.price_for(model?)?.cost(t))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn longest_prefix_and_cost() {
        let p = Pricing::default();
        assert_eq!(p.price_for("claude-opus-5-5").unwrap().input, 4.0);
        assert_eq!(p.price_for("claude-opus-5").unwrap().input, 5.0);
        assert_eq!(p.price_for("claude-opus-4-1-20250805").unwrap().input, 15.0);
        assert_eq!(p.price_for("claude-sonnet-4-6[1m]").unwrap().input, 3.0);
        assert!(p.price_for("gpt-x").is_none());
        let t = Tokens { input: 1_000_000, output: 1_000_000, cache_write_1h: 1_000_000, cache_read: 1_000_000, ..Default::default() };
        // 4 + 20 + 8 + 0.20
        assert!((p.cost(Some("claude-opus-5-5"), &t).unwrap() - 32.2).abs() < 1e-9);
    }
}
