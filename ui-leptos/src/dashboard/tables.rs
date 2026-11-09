//! Tabelas ranqueadas (projetos, modelos, conversas, ferramentas) e a comparação entre contas.

use super::fmt;
use super::types::*;
use crate::util::Dot;
use leptos::prelude::*;
use std::sync::Arc;

/// Linha de uma tabela ranqueada.
#[derive(Clone)]
pub struct RankRow {
    pub key: String,
    pub label: String,
    /// Texto secundário (caminho, conta...).
    pub sub: Option<String>,
    /// Cor da conta (bolinha), se houver.
    pub color: Option<String>,
    pub sum: Sum,
    pub tip: Option<String>,
}

/// Tabela com barra proporcional ao maior total. `on_pick` torna as linhas clicáveis.
#[component]
pub fn RankTable(
    rows: Vec<RankRow>,
    #[prop(into)] name_col: String,
    #[prop(optional)] on_pick: Option<Arc<dyn Fn(String) + Send + Sync>>,
    #[prop(optional, into)] pick_hint: Option<String>,
    #[prop(optional)] more: usize,
) -> impl IntoView {
    if rows.is_empty() {
        return view! { <p class="muted small">"Nada no período."</p> }.into_any();
    }
    let max = rows.iter().map(|r| r.sum.tokens.total()).max().unwrap_or(1).max(1) as f64;
    let total: u64 = rows.iter().map(|r| r.sum.tokens.total()).sum();
    let clickable = on_pick.is_some();
    view! {
        <table class="rank" class:clickable=clickable>
            <thead>
                <tr>
                    <th>{name_col}</th>
                    <th class="num">"Tokens"</th>
                    <th class="num">"Req."</th>
                    <th class="num" title="Custo equivalente em API (só referência)">"US$"</th>
                </tr>
            </thead>
            <tbody>
                {rows
                    .into_iter()
                    .map(|r| {
                        let t = r.sum.tokens.total();
                        let w = 100.0 * t as f64 / max;
                        let share = if total > 0 { 100.0 * t as f64 / total as f64 } else { 0.0 };
                        let key = r.key.clone();
                        let pick = on_pick.clone();
                        let title = r.tip.clone().or_else(|| pick_hint.clone()).unwrap_or_default();
                        view! {
                            <tr
                                title=title
                                on:click=move |_| {
                                    if let Some(f) = &pick {
                                        f(key.clone())
                                    }
                                }
                            >
                                <td class="name">
                                    <div class="name-line">
                                        {r.color.clone().map(|c| view! { <Dot color=c /> })}
                                        <span class="ellipsis">{r.label.clone()}</span>
                                    </div>
                                    {r.sub.clone().map(|s| view! { <div class="muted small ellipsis">{s}</div> })}
                                    <div class="rank-bar">
                                        <div style=format!("width:{w:.1}%")></div>
                                    </div>
                                </td>
                                <td class="num" title=format!("{} tokens · {} do total", fmt::int(t), fmt::pct(share))>{fmt::compact_u(t)}</td>
                                <td class="num">{fmt::compact_u(r.sum.requests)}</td>
                                <td class="num">{fmt::dec(r.sum.cost_usd, 2)}</td>
                            </tr>
                        }
                    })
                    .collect_view()}
            </tbody>
        </table>
        {(more > 0).then(|| view! { <p class="muted small">{format!("+ {more} não exibidos (exporte para ver todos)")}</p> })}
    }
    .into_any()
}

/// Ferramentas mais chamadas.
#[component]
pub fn ToolsTable(tools: Vec<(String, u64)>) -> impl IntoView {
    if tools.is_empty() {
        return view! { <p class="muted small">"Nenhuma chamada de ferramenta no período."</p> }.into_any();
    }
    let max = tools.iter().map(|t| t.1).max().unwrap_or(1).max(1) as f64;
    view! {
        <table class="rank">
            <thead>
                <tr>
                    <th>"Ferramenta"</th>
                    <th class="num">"Chamadas"</th>
                </tr>
            </thead>
            <tbody>
                {tools
                    .into_iter()
                    .take(30)
                    .map(|(n, c)| {
                        view! {
                            <tr>
                                <td class="name">
                                    <span class="ellipsis mono">{n}</span>
                                    <div class="rank-bar">
                                        <div style=format!("width:{:.1}%", 100.0 * c as f64 / max)></div>
                                    </div>
                                </td>
                                <td class="num">{fmt::int(c)}</td>
                            </tr>
                        }
                    })
                    .collect_view()}
            </tbody>
        </table>
    }
    .into_any()
}

/// "2026-11-08 14:00" -> "08/11/2026 14:00"; "2026-11-08" -> "08/11/2026".
pub fn peak_label(s: &str) -> String {
    let (d, rest) = s.split_once(' ').unwrap_or((s, ""));
    let p: Vec<&str> = d.split('-').collect();
    let date = if p.len() == 3 { format!("{}/{}/{}", p[2], p[1], p[0]) } else { d.to_string() };
    if rest.is_empty() {
        date
    } else {
        format!("{date} {rest}")
    }
}

/// Comparação lado a lado: métricas nas linhas, contas (e Total) nas colunas.
#[component]
pub fn CompareTable(rows: Vec<CompareRow>) -> impl IntoView {
    if rows.len() <= 1 {
        return view! { <p class="muted small">"Sem dados para comparar."</p> }.into_any();
    }
    type Metric = (&'static str, fn(&CompareRow) -> String);
    let metrics: Vec<Metric> = vec![
        ("Total de tokens", |r| fmt::compact_u(r.total.tokens.total())),
        ("Entrada", |r| fmt::compact_u(r.total.tokens.input)),
        ("Saída", |r| fmt::compact_u(r.total.tokens.output)),
        ("Thinking", |r| fmt::compact_u(r.total.tokens.thinking)),
        ("Cache write (5m + 1h)", |r| fmt::compact_u(r.total.tokens.cache_write_5m + r.total.tokens.cache_write_1h)),
        ("Cache read", |r| fmt::compact_u(r.total.tokens.cache_read)),
        ("Requisições", |r| fmt::int(r.total.requests)),
        ("Conversas", |r| fmt::int(r.sessions as u64)),
        ("Acerto de cache", |r| fmt::ratio(r.cache_hit_ratio)),
        ("Custo API (ref.)", |r| fmt::usd(r.total.cost_usd)),
        ("Média por hora ativa", |r| fmt::compact(r.averages.per_active_hour)),
        ("Média por hora corrida", |r| fmt::compact(r.averages.per_elapsed_hour)),
        ("Média por dia ativo", |r| fmt::compact(r.averages.per_active_day)),
        ("Média por dia corrido", |r| fmt::compact(r.averages.per_calendar_day)),
        ("Média por semana", |r| fmt::compact(r.averages.per_week)),
        ("Por requisição", |r| fmt::compact(r.averages.per_request)),
        ("Por conversa", |r| fmt::compact(r.averages.per_session)),
        ("Horas / dias ativos", |r| format!("{} h / {} d", r.averages.active_hours, r.averages.active_days)),
        ("Hora de pico", |r| r.peaks.hour.as_ref().map(|(l, v)| format!("{} ({})", peak_label(l), fmt::compact_u(*v))).unwrap_or("—".into())),
        ("Dia de pico", |r| r.peaks.day.as_ref().map(|(l, v)| format!("{} ({})", peak_label(l), fmt::compact_u(*v))).unwrap_or("—".into())),
        ("Modelo principal", |r| r.top_model.as_deref().map(fmt::model).unwrap_or("—".into())),
        ("Projeto principal", |r| r.top_project.as_deref().map(fmt::base).unwrap_or("—".into())),
        ("Buscas / fetches web", |r| format!("{} / {}", fmt::int(r.web_search), fmt::int(r.web_fetch))),
    ];
    let grand = rows.last().map(|r| r.total.tokens.total()).unwrap_or(0).max(1) as f64;
    view! {
        <div class="table-scroll">
            <table class="compare">
                <thead>
                    <tr>
                        <th></th>
                        {rows
                            .iter()
                            .map(|r| {
                                let is_total = r.account == "total";
                                let share = 100.0 * r.total.tokens.total() as f64 / grand;
                                view! {
                                    <th class="num" class:total=is_total>
                                        <div class="cmp-head">
                                            {(!is_total).then(|| view! { <Dot color=r.color.clone() /> })}
                                            {r.name.clone()}
                                        </div>
                                        {(!is_total).then(|| {
                                            view! {
                                                <div class="share-bar" title=format!("{} do total", fmt::pct(share))>
                                                    <div style=format!("width:{share:.1}%;background:{}", r.color)></div>
                                                </div>
                                            }
                                        })}
                                    </th>
                                }
                            })
                            .collect_view()}
                    </tr>
                </thead>
                <tbody>
                    {metrics
                        .into_iter()
                        .map(|(name, f)| {
                            view! {
                                <tr>
                                    <th class="metric">{name}</th>
                                    {rows
                                        .iter()
                                        .map(|r| view! { <td class="num" class:total=r.account == "total">{f(r)}</td> })
                                        .collect_view()}
                                </tr>
                            }
                        })
                        .collect_view()}
                </tbody>
            </table>
        </div>
    }
    .into_any()
}
