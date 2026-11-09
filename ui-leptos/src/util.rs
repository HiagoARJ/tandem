//! Formatação (datas relativas, percentuais) e pequenos componentes visuais reutilizáveis.

use crate::types::{Limits, LimitWindow};
use leptos::prelude::*;

/// ISO 8601 -> ms desde 1970 (via `Date.parse`).
pub fn parse_ms(iso: &str) -> Option<f64> {
    let v = js_sys::Date::parse(iso);
    (!v.is_nan()).then_some(v)
}

pub fn now_ms() -> f64 {
    js_sys::Date::now()
}

/// "agora", "há 5 min", "14:32" (hoje), "ontem", "há 3 dias", "12/10/26".
pub fn rel_time(iso: Option<&str>) -> String {
    let Some(ms) = iso.and_then(parse_ms) else { return String::new() };
    let d = js_sys::Date::new(&ms.into());
    let now = js_sys::Date::new_0();
    let diff_min = (now_ms() - ms) / 60_000.0;
    let same_day = d.get_date() == now.get_date() && d.get_month() == now.get_month() && d.get_full_year() == now.get_full_year();
    if diff_min < 1.0 {
        "agora".into()
    } else if diff_min < 60.0 {
        format!("há {} min", diff_min.floor() as i64)
    } else if same_day {
        format!("{:02}:{:02}", d.get_hours(), d.get_minutes())
    } else if diff_min < 60.0 * 48.0 && (now.get_day() + 7 - d.get_day()) % 7 == 1 {
        "ontem".into()
    } else if diff_min < 60.0 * 24.0 * 7.0 {
        format!("há {} dias", (diff_min / 1440.0).ceil() as i64)
    } else {
        format!("{:02}/{:02}/{:02}", d.get_date(), d.get_month() + 1, d.get_full_year() % 100)
    }
}

/// Data e hora completas (para tooltips).
pub fn full_time(iso: Option<&str>) -> String {
    let Some(ms) = iso.and_then(parse_ms) else { return String::new() };
    let d = js_sys::Date::new(&ms.into());
    format!(
        "{:02}/{:02}/{} {:02}:{:02}",
        d.get_date(),
        d.get_month() + 1,
        d.get_full_year(),
        d.get_hours(),
        d.get_minutes()
    )
}

/// "reinicia em 2h 10min" / "reinicia em 3 dias".
pub fn reset_in(iso: Option<&str>) -> String {
    let Some(ms) = iso.and_then(parse_ms) else { return String::new() };
    let min = ((ms - now_ms()) / 60_000.0).round() as i64;
    if min <= 0 {
        "janela já reiniciou".into()
    } else if min < 60 {
        format!("reinicia em {min} min")
    } else if min < 60 * 24 {
        format!("reinicia em {}h {:02}min", min / 60, min % 60)
    } else {
        format!("reinicia em {} dia(s) {}h", min / 1440, (min % 1440) / 60)
    }
}

/// "há 12 min" a partir de ms.
pub fn age_ms(ms: i64) -> String {
    if ms <= 0 {
        return "-".into();
    }
    let min = ((now_ms() - ms as f64) / 60_000.0).floor() as i64;
    match min {
        i64::MIN..=0 => "agora".into(),
        1..=59 => format!("há {min} min"),
        60..=2879 => format!("há {} h", min / 60),
        _ => format!("há {} dias", min / 1440),
    }
}

/// Classe de cor por nível de uso.
pub fn level_class(pct: f64) -> &'static str {
    if pct >= 90.0 {
        "lvl-crit"
    } else if pct >= 75.0 {
        "lvl-warn"
    } else {
        "lvl-ok"
    }
}

/// Barra horizontal de percentual (0–100).
#[component]
pub fn PctBar(percent: f64, #[prop(optional)] compact: bool) -> impl IntoView {
    let w = percent.clamp(0.0, 100.0);
    view! {
        <div class="pct-bar" class:compact=compact>
            <div class=format!("pct-fill {}", level_class(percent)) style=format!("width:{w:.1}%")></div>
        </div>
    }
}

/// Mini-barras 5h / semanal (barra de status e cartões de conta).
#[component]
pub fn MiniLimits(limits: Option<Limits>) -> impl IntoView {
    let Some(l) = limits else {
        return view! { <span class="muted small">"sem dados de limite"</span> }.into_any();
    };
    if l.other_identity {
        return view! { <span class="muted small" title="O cache de limites é de outra conta; abra uma conversa nesta conta para atualizar">"limites: cache de outra conta"</span> }
            .into_any();
    }
    let pick = |kind: &str, short: &'static str| -> Option<(LimitWindow, &'static str)> { l.window(kind).cloned().map(|w| (w, short)) };
    let items: Vec<_> = [pick("five_hour", "5h"), pick("seven_day", "sem")].into_iter().flatten().collect();
    let age = age_ms(l.fetched_ms);
    view! {
        <span class="mini-limits">
            {items
                .into_iter()
                .map(|(w, short)| {
                    let tip = format!("{}: {:.0}% · {} · atualizado {}", w.label, w.percent, reset_in(w.resets_at.as_deref()), age);
                    view! {
                        <span class="mini-limit" title=tip>
                            <span class="mini-label">{short}</span>
                            <PctBar percent=w.percent compact=true />
                            <span class="mini-pct">{format!("{:.0}%", w.percent)}</span>
                        </span>
                    }
                })
                .collect_view()}
        </span>
    }
    .into_any()
}

/// Bolinha com a cor da conta.
#[component]
pub fn Dot(#[prop(into)] color: String) -> impl IntoView {
    view! { <span class="dot" style=format!("background:{color}")></span> }
}
