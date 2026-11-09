//! Cartões de limite por conta (topo da tela "Consumo"): 5h, semanais (todos, Opus, Sonnet...),
//! ritmo %/h, ETA de 100%, aviso de estouro antes do reset, créditos extras, divisão por
//! superfície e idade do dado.

use super::api::Hub;
use super::fmt;
use super::types::*;
use crate::util::{level_class, parse_ms, reset_in, Dot, PctBar};
use leptos::prelude::*;

/// "há 3 min" a partir da idade em minutos.
pub fn age_label(age_min: Option<f64>) -> String {
    match age_min {
        None => "sem dados".into(),
        Some(m) if m < 1.0 => "agora".into(),
        Some(m) if m < 60.0 => format!("há {} min", m.floor() as i64),
        Some(m) if m < 48.0 * 60.0 => format!("há {} h", (m / 60.0).floor() as i64),
        Some(m) => format!("há {} dias", (m / 1440.0).floor() as i64),
    }
}

/// Texto da projeção de uma janela e se é um aviso.
pub fn projection_text(w: &WindowView, now_ms: f64) -> (String, bool) {
    let Some(p) = &w.projection else { return (String::new(), false) };
    if p.expired {
        return ("A janela já reiniciou desde a leitura; abra uma conversa nesta conta para atualizar.".into(), false);
    }
    let Some(rate) = p.recent_rate.or(p.avg_rate) else { return ("Ritmo ainda indefinido.".into(), false) };
    let kind = if p.recent_rate.is_some() { "recente" } else { "média da janela" };
    let rate_s = format!("Ritmo {}%/h ({kind})", fmt::dec(rate, 1));
    if rate <= 0.0 {
        return (format!("{rate_s} · sem consumo desde a última leitura"), false);
    }
    match p.hits_100_at.as_deref().and_then(parse_ms) {
        Some(eta) if eta < now_ms => (format!("{rate_s} na leitura; o dado está velho, abra uma conversa para atualizar"), false),
        Some(eta) if p.hits_before_reset => (format!("{rate_s} · 100% {} · vai estourar antes do reset", fmt::when(eta)), true),
        Some(eta) => (format!("{rate_s} · 100% {} (depois do reset)", fmt::when(eta)), false),
        None => (rate_s, false),
    }
}

#[component]
fn WindowRow(w: WindowView) -> impl IntoView {
    let hub = Hub::get();
    let sev = w.severity.clone().unwrap_or_default();
    let w2 = w.clone();
    let proj = move || {
        hub.now.track();
        projection_text(&w2, js_sys::Date::now())
    };
    let reset = w.resets_at.clone();
    let tip = format!(
        "{}: {} · medido {}{}",
        w.label,
        fmt::pct(w.percent),
        fmt::when(w.measured_ms as f64),
        if w.live { " (ao vivo, rate_limit_event)" } else { " (cache do CLI)" }
    );
    view! {
        <div class="lw" class:sev-warn=sev == "warning" class:sev-crit=sev == "critical" title=tip>
            <div class="lw-head">
                <span class="lw-label">{w.label.clone()}</span>
                <span class=format!("lw-pct {}", level_class(w.percent))>{fmt::pct(w.percent)}</span>
            </div>
            <PctBar percent=w.percent />
            <div class="lw-sub muted small">
                <span>
                    {move || {
                        hub.now.track();
                        reset_in(reset.as_deref())
                    }}
                </span>
                {w.resets_at.as_deref().and_then(parse_ms).map(|ms| view! { <span>{format!("({})", fmt::when(ms))}</span> })}
            </div>
            {move || {
                let (t, warn) = proj();
                (!t.is_empty()).then(|| view! { <div class="lw-proj small" class:warn=warn>{warn.then_some("⚠ ")}{t}</div> })
            }}
        </div>
    }
}

#[component]
pub fn LimitCard(l: AccountLimits) -> impl IntoView {
    let any_live = l.windows.iter().any(|w| w.live);
    let age = l.age_min;
    let stale = l.stale;
    let body = if !l.has_data && l.other_identity {
        view! { <p class="muted small">"O cache de limites é de outra conta. Abra uma conversa nesta conta para atualizar."</p> }.into_any()
    } else if !l.has_data {
        view! { <p class="muted small">"Sem dados de limite ainda. Eles aparecem depois do primeiro uso do CLI nesta conta."</p> }.into_any()
    } else {
        let extra = l.extra.clone().map(|e| {
            let status = if e.enabled {
                "ativado".to_string()
            } else {
                match e.disabled_reason.as_deref() {
                    Some("out_of_credits") => "desativado (sem créditos)".into(),
                    Some(r) => format!("desativado ({r})"),
                    None => "desativado".into(),
                }
            };
            view! {
                <div class="lc-extra">
                    <div class="lw-head">
                        <span class="lw-label">"Créditos extras"</span>
                        <span class="lw-pct">{fmt::pct(e.percent)}</span>
                    </div>
                    <PctBar percent=e.percent />
                    <div class="muted small">
                        {format!("{} de {} · {status}", fmt::money(e.used, &e.currency), fmt::money(e.limit, &e.currency))}
                    </div>
                </div>
            }
        });
        let breakdown = (!l.breakdown.is_empty()).then(|| {
            view! {
                <div class="lc-breakdown small">
                    <span class="muted">"Semana por superfície:"</span>
                    {l.breakdown
                        .iter()
                        .map(|(n, p)| view! { <span class="chip">{format!("{n} {}", fmt::pct(*p))}</span> })
                        .collect_view()}
                </div>
            }
        });
        view! {
            <div class="lc-windows">{l.windows.clone().into_iter().map(|w| view! { <WindowRow w=w /> }).collect_view()}</div>
            {extra}
            {breakdown}
        }
        .into_any()
    };
    view! {
        <div class="card lc" style=format!("--acc:{}", l.color)>
            <div class="card-head">
                <Dot color=l.color.clone() />
                <strong>{l.name.clone()}</strong>
                {any_live.then(|| view! { <span class="badge live" title="Inclui dados do rate_limit_event de uma conversa aberta">"ao vivo"</span> })}
                {(stale && l.has_data).then(|| view! { <span class="badge warn" title="Mais de 5 min desde a última medição">"desatualizado"</span> })}
                <span class="muted small" title="Idade da medição mais recente">
                    // A lista é relida a cada minuto (Hub), então a idade se mantém atual.
                    {match age {
                        Some(_) => format!("atualizado {}", age_label(age)),
                        None => "sem medição".into(),
                    }}
                </span>
            </div>
            {body}
        </div>
    }
}

/// Grade com um cartão por conta (cor da conta).
#[component]
pub fn LimitCards() -> impl IntoView {
    let hub = Hub::get();
    view! {
        <div class="cards lcards">
            <For each=move || hub.limits.get() key=|l| format!("{l:?}") let:l>
                <LimitCard l=l />
            </For>
            <Show when=move || hub.limits.with(|l| l.is_empty())>
                <p class="muted small">"Carregando limites…"</p>
            </Show>
        </div>
    }
}
