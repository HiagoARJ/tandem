//! Gráficos em SVG feitos à mão (nada de bibliotecas externas ou CDN).
//!
//! - [`StackedTokens`]: barras empilhadas por tipo de token na granularidade escolhida.
//! - [`LimitHistory`]: linha do % de 5h e semanal ao longo do tempo, com marcas de reset.
//! - [`BlocksChart`]: blocos de 5h (bloco ativo destacado, projeção tracejada).
//! - [`Heatmap`]: dia da semana × hora.
//!
//! Cores por papel (classes `s1`..`s6` e `h1`..`h7`, definidas por tema em `dashboard.css`);
//! contas usam a cor da conta. A largura acompanha o contêiner ([`use_width`]) para os textos
//! ficarem sempre no tamanho real (sem escalar o `viewBox`). O tooltip é o [`Tip`] do painel.

use super::fmt;
use super::types::*;
use crate::app::AppCtx;
use leptos::ev;
use leptos::html;
use leptos::prelude::*;
use std::collections::BTreeMap;
use std::time::Duration;

// ---------------------------------------------------------------------------
// Tooltip

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TipRow {
    /// Cor (`#rrggbb`) ou classe de série (`s1`...).
    pub swatch: Option<String>,
    pub label: String,
    pub value: String,
}

impl TipRow {
    pub fn new(swatch: Option<String>, label: impl Into<String>, value: impl Into<String>) -> Self {
        Self { swatch, label: label.into(), value: value.into() }
    }
    pub fn plain(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self::new(None, label, value)
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TipData {
    pub x: f64,
    pub y: f64,
    pub title: String,
    pub rows: Vec<TipRow>,
}

/// Tooltip flutuante do painel (um só, `position: fixed`).
#[derive(Clone, Copy)]
pub struct Tip(pub RwSignal<Option<TipData>>);

impl Tip {
    pub fn get() -> Self {
        expect_context::<Tip>()
    }
    pub fn show(&self, e: &ev::MouseEvent, title: impl Into<String>, rows: Vec<TipRow>) {
        self.0.set(Some(TipData { x: e.client_x() as f64, y: e.client_y() as f64, title: title.into(), rows }));
    }
    pub fn hide(&self) {
        self.0.set(None);
    }
}

fn swatch_view(s: Option<String>) -> impl IntoView {
    s.map(|s| {
        if s.starts_with('#') {
            view! { <span class="tip-sw" style=format!("background:{s}")></span> }.into_any()
        } else {
            view! { <span class=format!("tip-sw {s}")></span> }.into_any()
        }
    })
}

#[component]
pub fn TooltipLayer() -> impl IntoView {
    let tip = Tip::get();
    move || {
        tip.0.get().map(|t| {
            let vw = web_sys::window().and_then(|w| w.inner_width().ok()).and_then(|v| v.as_f64()).unwrap_or(1200.0);
            let vh = web_sys::window().and_then(|w| w.inner_height().ok()).and_then(|v| v.as_f64()).unwrap_or(800.0);
            let left = if t.x + 300.0 > vw { (t.x - 290.0).max(4.0) } else { t.x + 14.0 };
            let top = if t.y + 40.0 + 22.0 * t.rows.len() as f64 > vh { (t.y - 30.0 - 22.0 * t.rows.len() as f64).max(4.0) } else { t.y + 14.0 };
            view! {
                <div class="viz-tip" style=format!("left:{left}px;top:{top}px")>
                    <div class="tip-title">{t.title}</div>
                    {t.rows
                        .into_iter()
                        .map(|r| {
                            view! {
                                <div class="tip-row">
                                    {swatch_view(r.swatch)}
                                    <span class="tip-label">{r.label}</span>
                                    <span class="tip-value">{r.value}</span>
                                </div>
                            }
                        })
                        .collect_view()}
                </div>
            }
        })
    }
}

// ---------------------------------------------------------------------------
// Utilidades

/// Largura atual (px) de um contêiner. Mede ao montar, no resize e a cada 700 ms
/// (a aba pode ter estado oculta, com largura 0).
pub fn use_width(node: NodeRef<html::Div>) -> RwSignal<f64> {
    let w = RwSignal::new(0.0);
    let measure = move || {
        if let Some(el) = node.get_untracked() {
            let cw = el.client_width() as f64;
            if cw > 0.0 && (cw - w.get_untracked()).abs() >= 1.0 {
                w.set(cw);
            }
        }
    };
    request_animation_frame(measure);
    let h1 = window_event_listener(ev::resize, move |_| measure());
    let h2 = set_interval_with_handle(measure, Duration::from_millis(700)).ok();
    on_cleanup(move || {
        h1.remove();
        if let Some(h) = h2 {
            h.clear();
        }
    });
    w
}

/// Passo e máximo "redondos" para um eixo de 0 a `v` com cerca de `ticks` divisões.
pub fn nice_scale(v: f64, ticks: usize) -> (f64, f64) {
    if v <= 0.0 || !v.is_finite() {
        return (1.0, 1.0 * ticks as f64);
    }
    let raw = v / ticks.max(1) as f64;
    let mag = 10f64.powf(raw.log10().floor());
    let n = raw / mag;
    let step = mag * if n <= 1.0 { 1.0 } else if n <= 2.0 { 2.0 } else if n <= 2.5 { 2.5 } else if n <= 5.0 { 5.0 } else { 10.0 };
    (step, (v / step).ceil() * step)
}

const ML: f64 = 56.0; // margem esquerda (rótulos do eixo Y)
const MR: f64 = 14.0;
const MT: f64 = 10.0;
const MB: f64 = 26.0; // margem inferior (rótulos do eixo X)

/// Grade horizontal e rótulos do eixo Y.
fn y_axis(w: f64, plot_h: f64, step: f64, max: f64, label: impl Fn(f64) -> String) -> impl IntoView {
    let n = (max / step).round() as usize;
    (0..=n)
        .map(|i| {
            let v = step * i as f64;
            let y = MT + plot_h - plot_h * v / max;
            view! {
                <g class="axis">
                    <line class="grid" x1=ML x2=w - MR y1=y y2=y></line>
                    <text x=ML - 8.0 y=y + 4.0 text-anchor="end">{label(v)}</text>
                </g>
            }
        })
        .collect_view()
}

/// Escolhe quais índices recebem rótulo no eixo X (mínimo `min_px` entre eles).
fn label_every(n: usize, band: f64, min_px: f64) -> usize {
    if n == 0 {
        return 1;
    }
    ((min_px / band.max(0.01)).ceil() as usize).max(1)
}

// ---------------------------------------------------------------------------
// Série empilhada

/// Barras empilhadas por tipo de token. `hidden[i]` esconde a camada i (legenda clicável).
#[component]
pub fn StackedTokens(#[prop(into)] buckets: Signal<Vec<Bucket>>, #[prop(into)] gran: Signal<String>, hidden: RwSignal<[bool; 6]>) -> impl IntoView {
    let node = NodeRef::<html::Div>::new();
    let width = use_width(node);
    let tip = Tip::get();
    let chart = move || {
        let w = width.get().max(320.0);
        let h = 280.0;
        let (plot_w, plot_h) = (w - ML - MR, h - MT - MB);
        let bs = buckets.get();
        let g = gran.get();
        let hid = hidden.get();
        if bs.is_empty() {
            return view! { <div class="viz-empty">"Sem uso no período."</div> }.into_any();
        }
        let vis = |t: &Tokens| -> u64 { t.layers().iter().zip(hid).filter(|(_, h)| !h).map(|(v, _)| *v).sum() };
        let max_v = bs.iter().map(|b| vis(&b.sum.tokens)).max().unwrap_or(0) as f64;
        let (step, max) = nice_scale(max_v, 4);
        let n = bs.len();
        let band = plot_w / n as f64;
        let bw = (band * 0.72).clamp(1.0, 48.0);
        let every = label_every(n, band, 54.0);
        let ys = move |v: f64| plot_h * v / max;
        let bars = bs
            .iter()
            .enumerate()
            .map(|(i, b)| {
                let x0 = ML + band * i as f64;
                let x = x0 + (band - bw) / 2.0;
                let mut acc = 0.0;
                let segs = b
                    .sum
                    .tokens
                    .layers()
                    .iter()
                    .enumerate()
                    .filter(|(k, v)| !hid[*k] && **v > 0)
                    .map(|(k, v)| {
                        let hh = ys(*v as f64);
                        let y = MT + plot_h - acc - hh;
                        acc += hh;
                        let cls = format!("seg {}", TOKEN_KINDS[k].1);
                        view! { <rect class=cls x=x y=y width=bw height=hh.max(0.5)></rect> }
                    })
                    .collect_view();
                let label = (i % every == 0).then(|| {
                    view! { <text class="axis xl" x=x0 + band / 2.0 y=h - 8.0 text-anchor="middle">{fmt::axis_label(b.start, &g)}</text> }
                });
                let (bk, gg) = (b.clone(), g.clone());
                let show = move |e: ev::MouseEvent| {
                    let t = &bk.sum.tokens;
                    let mut rows: Vec<TipRow> = t
                        .layers()
                        .iter()
                        .enumerate()
                        .map(|(k, v)| TipRow::new(Some(TOKEN_KINDS[k].1.into()), TOKEN_KINDS[k].0, fmt::compact_u(*v)))
                        .collect();
                    rows.push(TipRow::plain("Total", fmt::compact_u(t.total())));
                    rows.push(TipRow::plain("Requisições", fmt::int(bk.sum.requests)));
                    rows.push(TipRow::plain("Custo API (ref.)", fmt::usd(bk.sum.cost_usd)));
                    tip.show(&e, fmt::bucket_label(bk.start, &gg), rows);
                };
                view! {
                    <g class="band">
                        <rect class="band-bg" x=x0 y=MT width=band height=plot_h></rect>
                        {segs}
                        {label}
                        <rect class="hit" x=x0 y=MT width=band height=plot_h on:mousemove=show on:mouseleave=move |_| tip.hide()></rect>
                    </g>
                }
            })
            .collect_view();
        view! {
            <svg class="viz" width=w height=h viewBox=format!("0 0 {w} {h}") role="img" aria-label="Tokens por período, empilhados por tipo">
                {y_axis(w, plot_h, step, max, fmt::compact)}
                {bars}
                <line class="baseline" x1=ML x2=w - MR y1=MT + plot_h y2=MT + plot_h></line>
            </svg>
        }
        .into_any()
    };
    view! {
        <div class="viz-legend">
            {TOKEN_KINDS
                .iter()
                .enumerate()
                .map(|(k, (label, cls))| {
                    view! {
                        <button
                            class="leg"
                            class:off=move || hidden.get()[k]
                            title="Mostrar/esconder"
                            on:click=move |_| hidden.update(|h| h[k] = !h[k])
                        >
                            <span class=format!("leg-sw {cls}")></span>
                            {*label}
                        </button>
                    }
                })
                .collect_view()}
        </div>
        <div class="viz-box" node_ref=node>
            {chart}
        </div>
    }
}

// ---------------------------------------------------------------------------
// Histórico de % dos limites

/// Linhas do % de 5h (contínua) e semanal (tracejada) por conta, com marcas de reset.
#[component]
pub fn LimitHistory(
    #[prop(into)] points: Signal<Vec<SnapPoint>>,
    /// Intervalo do eixo X (ms). `None` = do primeiro ao último ponto.
    #[prop(into)]
    range: Signal<(Option<f64>, f64)>,
    #[prop(into)] thresholds: Signal<Vec<u8>>,
) -> impl IntoView {
    let ctx = AppCtx::get();
    let node = NodeRef::<html::Div>::new();
    let width = use_width(node);
    let tip = Tip::get();
    let chart = move || {
        let w = width.get().max(320.0);
        let h = 240.0;
        let (plot_w, plot_h) = (w - ML - MR, h - MT - MB);
        let pts: Vec<SnapPoint> = points.get().into_iter().filter(|p| p.kind == "five_hour" || p.kind == "seven_day").collect();
        if pts.is_empty() {
            return view! {
                <div class="viz-empty">
                    "Ainda sem histórico de limites no período. Os snapshots são gravados quando o CLI atualiza o cache ou quando chega um evento ao vivo do chat."
                </div>
            }
            .into_any();
        }
        let (from, to) = range.get();
        let lo = from.unwrap_or_else(|| pts.iter().map(|p| p.ms).min().unwrap_or(0) as f64);
        let hi = to.max(lo + 60_000.0);
        let max_y = pts.iter().map(|p| p.percent).fold(100.0f64, f64::max);
        let xs = move |ms: f64| ML + plot_w * ((ms - lo) / (hi - lo)).clamp(0.0, 1.0);
        let ys = move |p: f64| MT + plot_h - plot_h * (p / max_y).clamp(0.0, 1.0);
        // Grupos (conta, tipo) -> pontos em ordem.
        let mut groups: BTreeMap<(String, String), Vec<SnapPoint>> = BTreeMap::new();
        for p in pts {
            groups.entry((p.account.clone(), p.kind.clone())).or_default().push(p);
        }
        let mut paths = vec![];
        let mut resets = vec![];
        let mut dots = vec![];
        for ((acc, kind), list) in &groups {
            let color = ctx.color_of(acc);
            let dashed = kind == "seven_day";
            // Quebra a linha quando a janela muda (resets_at diferente) e marca o reset.
            let mut d = String::new();
            let mut prev: Option<&SnapPoint> = None;
            for p in list {
                let new_window = prev.is_some_and(|q| q.resets_at != p.resets_at);
                if new_window {
                    if let Some(ms) = prev.and_then(|q| q.resets_at.as_deref()).and_then(crate::util::parse_ms) {
                        if ms >= lo && ms <= hi {
                            resets.push((xs(ms), color.clone(), if dashed { "reset semanal" } else { "reset 5h" }));
                        }
                    }
                }
                let cmd = if prev.is_none() || new_window { 'M' } else { 'L' };
                d.push_str(&format!("{cmd}{:.1},{:.1} ", xs(p.ms as f64), ys(p.percent)));
                prev = Some(p);
            }
            paths.push(view! {
                <path class="line" d=d stroke=color.clone() stroke-dasharray=if dashed { "6 4" } else { "none" }></path>
            });
            let name = ctx.account(acc).map(|a| a.name).unwrap_or_else(|| acc.clone());
            for p in list {
                let (x, y) = (xs(p.ms as f64), ys(p.percent));
                let label = format!("{} · {}", name, if dashed { "semanal" } else { "5h" });
                let (pc, ms, reset, col) = (p.percent, p.ms, p.resets_at.clone(), color.clone());
                let show = move |e: ev::MouseEvent| {
                    let mut rows = vec![TipRow::new(Some(col.clone()), label.clone(), fmt::pct(pc))];
                    if let Some(r) = reset.as_deref().and_then(crate::util::parse_ms) {
                        rows.push(TipRow::plain("Reset", fmt::when(r)));
                    }
                    tip.show(&e, fmt::day_time(ms / 1000), rows);
                };
                dots.push(view! {
                    <g class="dot-g">
                        <circle class="dot" cx=x cy=y r=2.5 fill=color.clone()></circle>
                        <circle class="hit" cx=x cy=y r=8 on:mousemove=show on:mouseleave=move |_| tip.hide()></circle>
                    </g>
                });
            }
        }
        // Eixo X: em períodos longos, marcas na meia-noite local (sem pular dias); em curtos, horas.
        let span_h = (hi - lo) / 3_600_000.0;
        let marks: Vec<f64> = if span_h > 36.0 {
            let first = js_sys::Date::new(&lo.into());
            first.set_hours(0);
            first.set_minutes(0);
            first.set_seconds(0);
            first.set_milliseconds(0);
            let mut v = vec![];
            let mut d = first.get_time() + 86_400_000.0;
            while d <= hi {
                v.push(d);
                // Soma 26h e volta para a meia-noite (horário de verão).
                let n = js_sys::Date::new(&(d + 26.0 * 3_600_000.0).into());
                n.set_hours(0);
                n.set_minutes(0);
                n.set_seconds(0);
                n.set_milliseconds(0);
                d = n.get_time();
            }
            let step = ((v.len() as f64 * 70.0) / plot_w).ceil().max(1.0) as usize;
            v.into_iter().step_by(step).collect()
        } else {
            (0..=6).map(|i| lo + (hi - lo) * i as f64 / 6.0).collect()
        };
        let xt = marks
            .into_iter()
            .map(|ms| {
                let t = (ms / 1000.0) as i64;
                let txt = if span_h <= 36.0 { fmt::time(t) } else { fmt::axis_label(t, "day") };
                let x = xs(ms);
                let anchor = if x < ML + 20.0 { "start" } else if x > w - MR - 20.0 { "end" } else { "middle" };
                view! { <text class="axis xl" x=x y=h - 8.0 text-anchor=anchor>{txt}</text> }
            })
            .collect_view();
        let th = thresholds
            .get()
            .into_iter()
            .map(|t| {
                let y = ys(t as f64);
                view! {
                    <g class="threshold">
                        <line x1=ML x2=w - MR y1=y y2=y></line>
                        <text x=w - MR - 2.0 y=y - 3.0 text-anchor="end">{format!("{t}%")}</text>
                    </g>
                }
            })
            .collect_view();
        let (step, max) = (25.0f64.max((max_y / 4.0 / 25.0).ceil() * 25.0), max_y);
        view! {
            <svg class="viz" width=w height=h viewBox=format!("0 0 {w} {h}") role="img" aria-label="Percentual dos limites ao longo do tempo">
                {y_axis(w, plot_h, step, max, |v| format!("{v:.0}%"))}
                {th}
                {resets
                    .into_iter()
                    .map(|(x, c, t)| {
                        view! {
                            <g class="reset-mark">
                                <line x1=x x2=x y1=MT y2=MT + plot_h stroke=c></line>
                                <title>{t}</title>
                            </g>
                        }
                    })
                    .collect_view()}
                {paths}
                {dots}
                {xt}
                <line class="baseline" x1=ML x2=w - MR y1=MT + plot_h y2=MT + plot_h></line>
            </svg>
        }
        .into_any()
    };
    view! {
        <div class="viz-box" node_ref=node>
            {chart}
        </div>
    }
}

// ---------------------------------------------------------------------------
// Blocos de 5h

/// Barras dos últimos blocos de 5h (todas as contas do filtro), na cor da conta. O bloco ativo
/// tem contorno e uma barra tracejada até a projeção do fim do bloco.
#[component]
pub fn BlocksChart(#[prop(into)] blocks: Signal<Vec<Block>>) -> impl IntoView {
    let ctx = AppCtx::get();
    let node = NodeRef::<html::Div>::new();
    let width = use_width(node);
    let tip = Tip::get();
    let chart = move || {
        let w = width.get().max(320.0);
        let h = 220.0;
        let (plot_w, plot_h) = (w - ML - MR, h - MT - MB);
        let all = blocks.get();
        let max_n = ((plot_w / 22.0) as usize).clamp(6, 60);
        let bs: Vec<Block> = all.iter().rev().take(max_n).rev().cloned().collect();
        if bs.is_empty() {
            return view! { <div class="viz-empty">"Sem blocos de 5h no período."</div> }.into_any();
        }
        let max_v = bs.iter().map(|b| b.projected_total.unwrap_or(0).max(b.sum.tokens.total())).max().unwrap_or(0) as f64;
        let (step, max) = nice_scale(max_v, 4);
        let n = bs.len();
        let band = plot_w / n as f64;
        let bw = (band * 0.7).clamp(2.0, 40.0);
        let every = label_every(n, band, 74.0);
        let ys = move |v: f64| plot_h * v / max;
        let bars = bs
            .iter()
            .enumerate()
            .map(|(i, b)| {
                let x0 = ML + band * i as f64;
                let x = x0 + (band - bw) / 2.0;
                let color = ctx.color_of(&b.account);
                let hh = ys(b.sum.tokens.total() as f64).max(1.0);
                let proj = b.projected_total.filter(|_| b.active).map(|p| {
                    let ph = ys(p as f64);
                    view! { <rect class="proj" x=x y=MT + plot_h - ph width=bw height=ph stroke=color.clone()></rect> }
                });
                let label = (i % every == 0).then(|| {
                    view! { <text class="axis xl" x=x0 + band / 2.0 y=h - 8.0 text-anchor="middle">{fmt::day_time(b.start)}</text> }
                });
                let name = ctx.account(&b.account).map(|a| a.name).unwrap_or_else(|| b.account.clone());
                let (bk, col) = (b.clone(), color.clone());
                let show = move |e: ev::MouseEvent| {
                    let mut rows = vec![
                        TipRow::new(Some(col.clone()), name.clone(), fmt::compact_u(bk.sum.tokens.total())),
                        TipRow::plain("Requisições", fmt::int(bk.sum.requests)),
                        TipRow::plain("Burn rate", format!("{}/min", fmt::compact(bk.burn_per_min))),
                        TipRow::plain("Custo API (ref.)", fmt::usd(bk.sum.cost_usd)),
                        TipRow::plain("Uso", format!("{} → {}", fmt::time(bk.first), fmt::time(bk.last))),
                    ];
                    if let Some(p) = bk.projected_total.filter(|_| bk.active) {
                        rows.push(TipRow::plain("Projeção do bloco", fmt::compact_u(p)));
                    }
                    let title = format!("{}{} – {}", if bk.active { "Bloco ativo · " } else { "" }, fmt::day_time(bk.start), fmt::time(bk.end));
                    tip.show(&e, title, rows);
                };
                view! {
                    <g class="band" class:active=b.active>
                        <rect class="band-bg" x=x0 y=MT width=band height=plot_h></rect>
                        {proj}
                        <rect class="block" x=x y=MT + plot_h - hh width=bw height=hh fill=color.clone()></rect>
                        {label}
                        <rect class="hit" x=x0 y=MT width=band height=plot_h on:mousemove=show on:mouseleave=move |_| tip.hide()></rect>
                    </g>
                }
            })
            .collect_view();
        view! {
            <svg class="viz" width=w height=h viewBox=format!("0 0 {w} {h}") role="img" aria-label="Tokens por bloco de 5 horas">
                {y_axis(w, plot_h, step, max, fmt::compact)}
                {bars}
                <line class="baseline" x1=ML x2=w - MR y1=MT + plot_h y2=MT + plot_h></line>
            </svg>
        }
        .into_any()
    };
    view! {
        <div class="viz-box" node_ref=node>
            {chart}
        </div>
    }
}

// ---------------------------------------------------------------------------
// Heatmap

/// Dia da semana (linhas, seg a dom) × hora (colunas). Escala sequencial de um só tom.
#[component]
pub fn Heatmap(#[prop(into)] data: Signal<Vec<Vec<u64>>>) -> impl IntoView {
    let node = NodeRef::<html::Div>::new();
    let width = use_width(node);
    let tip = Tip::get();
    let chart = move || {
        let w = width.get().max(320.0);
        let grid = data.get();
        if grid.len() != 7 || grid.iter().all(|r| r.iter().all(|v| *v == 0)) {
            return view! { <div class="viz-empty">"Sem uso no período."</div> }.into_any();
        }
        let left = 40.0;
        let cw = ((w - left - 8.0) / 24.0).max(8.0);
        let chh = 22.0;
        let top = 18.0;
        let h = top + chh * 7.0 + 4.0;
        let max = grid.iter().flatten().copied().max().unwrap_or(1).max(1) as f64;
        let cells = grid
            .iter()
            .enumerate()
            .flat_map(|(d, row)| {
                row.iter().enumerate().map(move |(hr, v)| (d, hr, *v)).collect::<Vec<_>>()
            })
            .map(|(d, hr, v)| {
                // Raiz quadrada: a distribuição é muito assimétrica (poucas horas de pico).
                let lvl = if v == 0 { 0 } else { (((v as f64 / max).sqrt() * 7.0).ceil() as usize).clamp(1, 7) };
                let (x, y) = (left + cw * hr as f64, top + chh * d as f64);
                let show = move |e: ev::MouseEvent| {
                    tip.show(&e, format!("{} · {:02}:00–{:02}:59", fmt::DIAS_SEG[d], hr, hr), vec![TipRow::plain("Tokens", fmt::compact_u(v))]);
                };
                view! {
                    <rect
                        class=format!("cell h{lvl}")
                        x=x + 1.0
                        y=y + 1.0
                        width=(cw - 2.0).max(1.0)
                        height=chh - 2.0
                        rx=3
                        on:mousemove=show
                        on:mouseleave=move |_| tip.hide()
                    ></rect>
                }
            })
            .collect_view();
        let hours = (0..24)
            .filter(|h| h % 3 == 0)
            .map(|hr| view! { <text class="axis" x=left + cw * hr as f64 + cw / 2.0 y=12.0 text-anchor="middle">{format!("{hr}h")}</text> })
            .collect_view();
        let days = fmt::DIAS_SEG
            .iter()
            .enumerate()
            .map(|(d, n)| view! { <text class="axis" x=left - 8.0 y=top + chh * d as f64 + chh / 2.0 + 4.0 text-anchor="end">{*n}</text> })
            .collect_view();
        view! {
            <svg class="viz" width=w height=h viewBox=format!("0 0 {w} {h}") role="img" aria-label="Uso por dia da semana e hora">
                {hours}
                {days}
                {cells}
            </svg>
        }
        .into_any()
    };
    view! {
        <div class="viz-box" node_ref=node>
            {chart}
        </div>
        <div class="heat-legend muted small">
            "menos"
            {(1..=7).map(|l| view! { <span class=format!("heat-sw h{l}")></span> }).collect_view()}
            "mais"
        </div>
    }
}
