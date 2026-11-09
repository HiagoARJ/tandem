//! Tipos do JSON dos comandos `metrics_*` (`src-tauri/src/commands/metrics.rs`).
//! Todos com `#[serde(default)]` para tolerar campos novos ou ausentes.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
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
    pub fn total(&self) -> u64 {
        self.input + self.output + self.cache_write_5m + self.cache_write_1h + self.cache_read
    }
    /// Valores das camadas do gráfico empilhado (mesma ordem de [`TOKEN_KINDS`]).
    /// "Saída" exclui o thinking, que vira camada própria.
    pub fn layers(&self) -> [u64; 6] {
        [
            self.input,
            self.output.saturating_sub(self.thinking),
            self.thinking.min(self.output),
            self.cache_write_5m,
            self.cache_write_1h,
            self.cache_read,
        ]
    }
}

/// (rótulo, classe CSS da cor) das camadas de token, em ordem fixa.
pub const TOKEN_KINDS: [(&str, &str); 6] = [
    ("Entrada", "s1"),
    ("Saída", "s2"),
    ("Thinking", "s3"),
    ("Cache write 5m", "s4"),
    ("Cache write 1h", "s5"),
    ("Cache read", "s6"),
];

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sum {
    pub tokens: Tokens,
    pub requests: u64,
    pub cost_usd: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Bucket {
    pub label: String,
    pub start: i64,
    pub sum: Sum,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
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

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Peaks {
    pub hour: Option<(String, u64)>,
    pub day: Option<(String, u64)>,
    pub session: Option<(String, u64)>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Block {
    pub account: String,
    pub start: i64,
    pub end: i64,
    pub first: i64,
    pub last: i64,
    pub sum: Sum,
    pub active: bool,
    pub burn_per_min: f64,
    pub projected_total: Option<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionInfo {
    pub account: String,
    pub path: Option<String>,
    pub cwd: Option<String>,
    pub title: String,
    pub updated: Option<String>,
}

/// `metrics_report`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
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
    pub tools: Vec<(String, u64)>,
    /// [dia da semana 0=seg][hora] -> tokens.
    pub heatmap: Vec<Vec<u64>>,
    pub from: Option<i64>,
    pub to: i64,
    pub granularity: String,
    pub sessions_info: HashMap<String, SessionInfo>,
    /// Tamanho real das listas antes do corte (`sessions`, `projects`, `blocks`, `tools`).
    pub counts: HashMap<String, usize>,
    pub generated_ms: i64,
}

/// Filtro do `metrics_report` (e da exportação).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ReportFilter {
    pub accounts: Option<Vec<String>>,
    pub project: Option<String>,
    pub session: Option<String>,
    pub model: Option<String>,
    /// "24h" | "7d" | "30d" | "90d" | "all" | "custom".
    pub period: Option<String>,
    pub from: Option<i64>,
    pub to: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Projection {
    pub avg_rate: Option<f64>,
    pub recent_rate: Option<f64>,
    /// ISO 8601.
    pub hits_100_at: Option<String>,
    pub hits_before_reset: bool,
    pub hours_to_reset: Option<f64>,
    pub expired: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowView {
    pub kind: String,
    pub label: String,
    pub short: String,
    pub percent: f64,
    pub resets_at: Option<String>,
    pub severity: Option<String>,
    pub hours: f64,
    pub measured_ms: i64,
    pub live: bool,
    pub projection: Option<Projection>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Extra {
    pub enabled: bool,
    pub used: f64,
    pub limit: f64,
    pub percent: f64,
    pub currency: String,
    pub disabled_reason: Option<String>,
}

/// `metrics_limits` (uma por conta).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AccountLimits {
    pub account: String,
    pub name: String,
    pub color: String,
    pub has_data: bool,
    pub other_identity: bool,
    pub fetched_ms: i64,
    pub updated_ms: i64,
    pub age_min: Option<f64>,
    pub stale: bool,
    pub windows: Vec<WindowView>,
    pub extra: Option<Extra>,
    pub breakdown: Vec<(String, f64)>,
}

impl AccountLimits {
    pub fn window(&self, kind: &str) -> Option<&WindowView> {
        self.windows.iter().find(|w| w.kind == kind)
    }
}

/// `metrics_limit_history`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SnapPoint {
    pub account: String,
    pub kind: String,
    pub ms: i64,
    pub percent: f64,
    pub resets_at: Option<String>,
}

/// `metrics_compare` (a última linha é `account = "total"`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CompareRow {
    pub account: String,
    pub name: String,
    pub color: String,
    pub total: Sum,
    pub sessions: usize,
    pub cache_hit_ratio: f64,
    pub web_search: u64,
    pub web_fetch: u64,
    pub averages: Averages,
    pub peaks: Peaks,
    pub first_ts: Option<i64>,
    pub last_ts: Option<i64>,
    pub top_model: Option<String>,
    pub top_project: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Facet {
    pub value: String,
    pub account: Option<String>,
    pub total: u64,
}

/// `metrics_facets`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Facets {
    pub projects: Vec<Facet>,
    pub models: Vec<Facet>,
}

/// `metrics_get_prefs` / `metrics_set_prefs` / `metrics_set_thresholds`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub thresholds: Vec<u8>,
    pub notify_limits: bool,
    pub notify_done: bool,
    pub notify_permission: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self { thresholds: vec![50, 75, 90], notify_limits: true, notify_done: true, notify_permission: true }
    }
}

/// `metrics_status`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct IndexStatus {
    pub indexing: bool,
    pub last_run_ms: i64,
    pub last_duration_ms: i64,
    pub last_events: usize,
    pub total_events: i64,
    pub last_error: Option<String>,
}

/// Payload de `notification-clicked`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotificationClick {
    pub kind: Option<String>,
    pub account: Option<String>,
    pub tab_id: Option<serde_json::Value>,
}
