//! Barra de status: conta da aba ativa (ou a padrão), login e mini-barras 5h/semanal com
//! tooltip (%, reset, ritmo, ETA, idade do dado). Clicar nas barras abre a aba "Consumo".
//! À direita, as outras contas em versão compacta e o `claude.exe` em uso.
//!
//! Os limites vêm do [`Hub`] de métricas (cache do CLI + `rate_limit_event` ao vivo), que se
//! atualiza com `limits-updated` e `metrics-updated`.

use crate::app::AppCtx;
use crate::dashboard::api::Hub;
use crate::dashboard::fmt;
use crate::dashboard::limits::{age_label, projection_text};
use crate::dashboard::types::{AccountLimits, WindowView};
use crate::types::TabKind;
use crate::util::{level_class, reset_in, Dot, PctBar};
use leptos::prelude::*;

/// Texto do tooltip de uma janela.
fn window_tip(l: &AccountLimits, w: &WindowView) -> String {
    let mut s = format!("{} — {}: {}", l.name, w.label, fmt::pct(w.percent));
    let r = reset_in(w.resets_at.as_deref());
    if !r.is_empty() {
        s.push_str(&format!("\n{r}"));
    }
    let (p, warn) = projection_text(w, js_sys::Date::now());
    if !p.is_empty() {
        s.push_str(&format!("\n{}{p}", if warn { "⚠ " } else { "" }));
    }
    s.push_str(&format!(
        "\nMedido {} ({})",
        age_label(Some(((js_sys::Date::now() - w.measured_ms as f64) / 60_000.0).max(0.0))),
        if w.live { "ao vivo" } else { "cache do CLI" }
    ));
    s.push_str("\nClique para abrir Consumo");
    s
}

/// Mini-barras 5h e semanal de uma conta.
#[component]
fn SbLimits(l: Option<AccountLimits>) -> impl IntoView {
    let ctx = AppCtx::get();
    let open = move |_| {
        ctx.open(TabKind::Usage);
    };
    let Some(l) = l.filter(|l| l.has_data) else {
        return view! {
            <span class="muted small sb-limits" title="Sem dados de limite ainda · clique para abrir Consumo" on:click=open>
                "sem dados de limite"
            </span>
        }
        .into_any();
    };
    let items: Vec<WindowView> = ["five_hour", "seven_day"].iter().filter_map(|k| l.window(k).cloned()).collect();
    let warn = l.windows.iter().any(|w| w.projection.as_ref().is_some_and(|p| p.hits_before_reset && !p.expired));
    view! {
        <span class="mini-limits sb-limits" on:click=open>
            {items
                .into_iter()
                .map(|w| {
                    let tip = window_tip(&l, &w);
                    let expired = w.projection.as_ref().is_some_and(|p| p.expired);
                    view! {
                        <span class="mini-limit" class:expired=expired title=tip>
                            <span class="mini-label">{if w.kind == "five_hour" { "5h" } else { "sem" }}</span>
                            <PctBar percent=w.percent compact=true />
                            <span class=format!("mini-pct {}", if w.percent >= 75.0 { level_class(w.percent) } else { "" })>
                                {fmt::pct(w.percent)}
                            </span>
                        </span>
                    }
                })
                .collect_view()}
            {warn.then(|| view! { <span class="sb-warn" title="No ritmo atual, algum limite estoura antes do reset">"⚠"</span> })}
            {l.stale.then(|| view! { <span class="muted small" title="Dado com mais de 5 min">{age_label(l.age_min)}</span> })}
        </span>
    }
    .into_any()
}

#[component]
pub fn StatusBar() -> impl IntoView {
    let ctx = AppCtx::get();
    let hub = Hub::get();
    let current = Memo::new(move |_| {
        let id = ctx.active_account().or_else(|| ctx.config.with(|c| c.as_ref().map(|c| c.default_account.clone())))?;
        ctx.account(&id)
    });
    let others = Memo::new(move |_| {
        let cur = current.get().map(|a| a.id);
        ctx.accounts.get().into_iter().filter(|a| Some(&a.id) != cur.as_ref()).collect::<Vec<_>>()
    });
    view! {
        <footer class="statusbar">
            {move || {
                current
                    .get()
                    .map(|a| {
                        hub.now.track();
                        let l = hub.limits_of(&a.id);
                        view! {
                            <span class="sb-acc" style=format!("--acc:{}", a.color)>
                                <Dot color=a.color.clone() />
                                <strong>{a.name.clone()}</strong>
                                <span class="muted">{a.identity_label()}</span>
                            </span>
                            <SbLimits l=l />
                        }
                    })
            }}
            <span class="grow"></span>
            {move || {
                others
                    .get()
                    .into_iter()
                    .map(|a| {
                        let l = hub.limits_of(&a.id).filter(|l| l.has_data);
                        let five = l.as_ref().and_then(|l| l.window("five_hour").map(|w| w.percent));
                        let week = l.as_ref().and_then(|l| l.window("seven_day").map(|w| w.percent));
                        let txt = match (five, week) {
                            (Some(f), Some(w)) => format!("5h {} · sem {}", fmt::pct(f), fmt::pct(w)),
                            (Some(f), None) => format!("5h {}", fmt::pct(f)),
                            (None, Some(w)) => format!("sem {}", fmt::pct(w)),
                            _ => "—".into(),
                        };
                        let tip = match &l {
                            Some(l) => l
                                .windows
                                .iter()
                                .filter(|w| w.kind == "five_hour" || w.kind == "seven_day")
                                .map(|w| window_tip(l, w))
                                .collect::<Vec<_>>()
                                .join("\n\n"),
                            None => format!("{} · {}", a.name, a.identity_label()),
                        };
                        view! {
                            <span class="sb-other" title=tip on:click=move |_| { ctx.open(TabKind::Usage); }>
                                <Dot color=a.color.clone() />
                                {a.name.clone()}
                                <span class="muted">{txt}</span>
                            </span>
                        }
                    })
                    .collect_view()
            }}
            {move || {
                ctx.config
                    .get()
                    .map(|c| match (c.claude_exe, c.claude_exe_error) {
                        (Some(p), _) => view! { <span class="sb-exe muted" title=p>"claude ✓"</span> }.into_any(),
                        (None, e) => view! { <span class="sb-exe err" title=e.unwrap_or_default()>"claude.exe não encontrado"</span> }.into_any(),
                    })
            }}
            {move || {
                let n = ctx.tabs.with(|t| t.iter().filter(|t| matches!(t.kind, TabKind::Chat(_))).count());
                (n > 0).then(|| view! { <span class="muted">{format!("{n} aba(s) de chat")}</span> })
            }}
        </footer>
    }
}
