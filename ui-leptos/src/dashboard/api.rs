//! Wrappers dos comandos `metrics_*` e o [`Hub`] de métricas: estado global (limites efetivos,
//! contadores de atualização) compartilhado pela tela "Consumo" e pela barra de status.
//!
//! O `Hub` é criado uma vez no `App` (`Hub::install`) e registra os ouvintes de
//! `metrics-updated`, `limits-updated`, `config-changed` e `notification-clicked`.

use super::types::*;
use crate::api::{invoke, listen};
use crate::app::AppCtx;
use crate::types::TabKind;
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};
use std::time::Duration;

/// Nomes dos eventos de métricas.
pub mod events {
    /// `{accounts, events, duration_ms}`: fim de uma indexação.
    pub const METRICS_UPDATED: &str = "metrics-updated";
    /// `{account}`: limites de uma conta mudaram (cache do CLI ou `rate_limit_event`).
    pub const LIMITS_UPDATED: &str = "limits-updated";
    /// `{kind, account, tab_id}`: clique numa notificação do Windows.
    pub const NOTIFICATION_CLICKED: &str = "notification-clicked";
}

pub async fn report(filter: &ReportFilter, granularity: &str) -> Result<Report, String> {
    invoke("metrics_report", json!({ "filter": filter, "granularity": granularity })).await
}

pub async fn limits() -> Result<Vec<AccountLimits>, String> {
    invoke("metrics_limits", json!({})).await
}

pub async fn limit_history(accounts: Option<Vec<String>>, period: &str, from: Option<i64>, to: Option<i64>) -> Result<Vec<SnapPoint>, String> {
    invoke("metrics_limit_history", json!({ "accounts": accounts, "period": period, "from": from, "to": to })).await
}

pub async fn compare(accounts: Option<Vec<String>>, period: &str, from: Option<i64>, to: Option<i64>) -> Result<Vec<CompareRow>, String> {
    invoke("metrics_compare", json!({ "accounts": accounts, "period": period, "from": from, "to": to })).await
}

pub async fn facets(accounts: Option<Vec<String>>) -> Result<Facets, String> {
    invoke("metrics_facets", json!({ "accounts": accounts })).await
}

/// `table`: series | projects | models | sessions | blocks | accounts | tools. `format`: csv | json.
/// Devolve o caminho gravado.
pub async fn export(filter: &ReportFilter, granularity: &str, table: &str, format: &str, path: Option<String>) -> Result<String, String> {
    invoke(
        "metrics_export",
        json!({ "filter": filter, "granularity": granularity, "table": table, "format": format, "path": path }),
    )
    .await
}

pub async fn get_prefs() -> Result<Prefs, String> {
    invoke("metrics_get_prefs", json!({})).await
}

pub async fn set_prefs(limits: Option<bool>, done: Option<bool>, permission: Option<bool>) -> Result<Prefs, String> {
    invoke("metrics_set_prefs", json!({ "notify_limits": limits, "notify_done": done, "notify_permission": permission })).await
}

pub async fn set_thresholds(t: &[u8]) -> Result<Prefs, String> {
    invoke("metrics_set_thresholds", json!({ "thresholds": t })).await
}

pub async fn reindex() -> Result<(), String> {
    invoke("metrics_reindex", json!({})).await
}

pub async fn status() -> Result<IndexStatus, String> {
    invoke("metrics_status", json!({})).await
}

pub async fn test_notification() -> Result<(), String> {
    invoke("metrics_test_notification", json!({})).await
}

/// Estado global de métricas (só sinais: `Copy`).
#[derive(Clone, Copy)]
pub struct Hub {
    /// Limites efetivos de todas as contas (ordem da configuração).
    pub limits: RwSignal<Vec<AccountLimits>>,
    /// Incrementa a cada `metrics-updated` (dados de tokens mudaram).
    pub data_tick: RwSignal<u64>,
    /// Incrementa a cada `limits-updated`.
    pub limits_tick: RwSignal<u64>,
    pub status: RwSignal<IndexStatus>,
    /// "Agora" em ms, atualizado a cada 30 s (contagens regressivas e "há X min").
    pub now: RwSignal<f64>,
}

impl Hub {
    /// Cria o hub, liga os eventos e fornece o contexto. Chamar uma vez, no `App`, depois do `AppCtx`.
    pub fn install(ctx: AppCtx) -> Self {
        let hub = Hub {
            limits: RwSignal::new(vec![]),
            data_tick: RwSignal::new(0),
            limits_tick: RwSignal::new(0),
            status: RwSignal::new(IndexStatus::default()),
            now: RwSignal::new(js_sys::Date::now()),
        };
        provide_context(hub);
        hub.reload_limits();
        hub.reload_status();
        listen::<Value>(events::METRICS_UPDATED, move |_| {
            hub.data_tick.update(|t| *t += 1);
            hub.reload_limits();
            hub.reload_status();
        });
        listen::<Value>(events::LIMITS_UPDATED, move |_| {
            hub.limits_tick.update(|t| *t += 1);
            hub.reload_limits();
        });
        listen::<Value>(crate::api::events::CONFIG_CHANGED, move |_| hub.reload_limits());
        listen::<NotificationClick>(events::NOTIFICATION_CLICKED, move |p| {
            // Aba de chat ainda aberta? Vai para ela. Alerta de limite: abre "Consumo".
            let tab = p.tab_id.as_ref().and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok()))).map(|t| t as u32);
            let exists = tab.is_some_and(|id| ctx.tabs.with_untracked(|t| t.iter().any(|x| x.id == id)));
            if exists {
                ctx.active.set(tab);
            } else if p.kind.as_deref() == Some("limits") {
                ctx.open(TabKind::Usage);
            }
        });
        let _ = set_interval_with_handle(
            move || {
                hub.now.set(js_sys::Date::now());
            },
            Duration::from_secs(30),
        );
        // A idade do dado e o ritmo mudam com o tempo; o backend também reage a arquivos.
        let _ = set_interval_with_handle(move || hub.reload_limits(), Duration::from_secs(60));
        hub
    }

    pub fn get() -> Self {
        expect_context::<Hub>()
    }

    pub fn reload_limits(self) {
        spawn_local(async move {
            if let Ok(l) = limits().await {
                self.limits.set(l);
            }
        });
    }

    pub fn reload_status(self) {
        spawn_local(async move {
            if let Ok(s) = status().await {
                self.status.set(s);
            }
        });
    }

    /// Limites de uma conta.
    pub fn limits_of(&self, id: &str) -> Option<AccountLimits> {
        self.limits.with(|l| l.iter().find(|a| a.account == id).cloned())
    }
}
