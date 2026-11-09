//! Tela "Consumo" (Fase 6): limites por conta, filtros, KPIs, médias e picos, gráficos
//! (série empilhada, % dos limites, blocos de 5h, heatmap), rankings, comparação entre contas,
//! exportação e alertas.
//!
//! Submódulos:
//! - `api`: wrappers dos comandos `metrics_*` e o [`api::Hub`] (estado global de métricas,
//!   também usado pela barra de status);
//! - `types`: tipos do JSON; `fmt`: números/datas em pt-BR;
//! - `charts`: SVG feito à mão + tooltip; `limits`: cartões por conta;
//! - `tables`: rankings e comparação; `settings`: exportação e preferências.

pub mod api;
mod charts;
pub mod fmt;
pub mod limits;
mod settings;
mod tables;
pub mod types;

use crate::app::AppCtx;
use crate::types::{ChatTarget, SessionRef, TabKind};
use crate::util::Dot;
use api::Hub;
use charts::{BlocksChart, Heatmap, LimitHistory, StackedTokens, Tip, TooltipLayer};
use leptos::prelude::*;
use leptos::task::spawn_local;
use std::sync::Arc;
use tables::{CompareTable, RankRow, RankTable, ToolsTable};
use types::*;

/// Filtros do painel (só sinais).
#[derive(Clone, Copy)]
pub struct Filters {
    /// Vazio = todas as contas.
    pub accounts: RwSignal<Vec<String>>,
    /// Prefixo de pasta (vazio = todos).
    pub project: RwSignal<String>,
    /// Prefixo do modelo (vazio = todos).
    pub model: RwSignal<String>,
    /// "24h" | "7d" | "30d" | "90d" | "all" | "custom".
    pub period: RwSignal<String>,
    /// "AAAA-MM-DD" (período personalizado).
    pub custom_from: RwSignal<String>,
    pub custom_to: RwSignal<String>,
    /// "hour" | "day" | "week" | "month".
    pub gran: RwSignal<String>,
}

/// "AAAA-MM-DD" -> unix (s) da meia-noite local.
fn date_input_ts(s: &str) -> Option<i64> {
    if s.len() != 10 {
        return None;
    }
    let v = js_sys::Date::new(&format!("{s}T00:00:00").into()).get_time();
    (!v.is_nan()).then(|| (v / 1000.0) as i64)
}

/// Unix (s) -> "AAAA-MM-DD" local.
fn ts_date_input(ts: i64) -> String {
    let d = js_sys::Date::new(&((ts as f64) * 1000.0).into());
    format!("{}-{:02}-{:02}", d.get_full_year(), d.get_month() + 1, d.get_date())
}

impl Filters {
    fn new() -> Self {
        let now = (js_sys::Date::now() / 1000.0) as i64;
        Self {
            accounts: RwSignal::new(vec![]),
            project: RwSignal::new(String::new()),
            model: RwSignal::new(String::new()),
            period: RwSignal::new("7d".into()),
            custom_from: RwSignal::new(ts_date_input(now - 14 * 86400)),
            custom_to: RwSignal::new(ts_date_input(now)),
            gran: RwSignal::new("day".into()),
        }
    }

    fn accounts_opt(accs: Vec<String>) -> Option<Vec<String>> {
        (!accs.is_empty()).then_some(accs)
    }

    /// Intervalo do período personalizado (o dia final entra inteiro).
    fn custom_range(from: &str, to: &str) -> (Option<i64>, Option<i64>) {
        (date_input_ts(from), date_input_ts(to).map(|t| t + 86400))
    }

    fn build(accs: Vec<String>, project: String, model: String, period: String, cf: String, ct: String) -> ReportFilter {
        let (from, to) = if period == "custom" { Self::custom_range(&cf, &ct) } else { (None, None) };
        ReportFilter {
            accounts: Self::accounts_opt(accs),
            project: (!project.is_empty()).then_some(project),
            session: None,
            model: (!model.is_empty()).then_some(model),
            period: Some(period),
            from,
            to,
        }
    }

    /// Filtro atual (rastreado: usar dentro de efeitos).
    pub fn to_filter(&self) -> ReportFilter {
        Self::build(self.accounts.get(), self.project.get(), self.model.get(), self.period.get(), self.custom_from.get(), self.custom_to.get())
    }

    pub fn to_filter_untracked(&self) -> ReportFilter {
        Self::build(
            self.accounts.get_untracked(),
            self.project.get_untracked(),
            self.model.get_untracked(),
            self.period.get_untracked(),
            self.custom_from.get_untracked(),
            self.custom_to.get_untracked(),
        )
    }

    /// (período, from, to) para comandos que recebem o período solto.
    fn period_args(&self) -> (String, Option<i64>, Option<i64>) {
        let p = self.period.get();
        let (f, t) = if p == "custom" { Self::custom_range(&self.custom_from.get(), &self.custom_to.get()) } else { (None, None) };
        (p, f, t)
    }
}

/// Barra de filtros (uma linha acima dos gráficos).
#[component]
fn FilterBar(filters: Filters, facets: RwSignal<Facets>) -> impl IntoView {
    let ctx = AppCtx::get();
    let f = filters;
    let toggle_acc = move |id: String| {
        f.accounts.update(|a| {
            if let Some(i) = a.iter().position(|x| *x == id) {
                a.remove(i);
            } else {
                a.push(id);
            }
        });
        f.project.set(String::new());
    };
    let set_period = move |p: String| {
        // Granularidade que faz sentido para o período (o usuário pode trocar depois).
        let g = match p.as_str() {
            "24h" => "hour",
            "7d" | "30d" => "day",
            "90d" => "week",
            "all" => "month",
            _ => "day",
        };
        f.gran.set(g.into());
        f.period.set(p);
    };
    const PERIODS: [(&str, &str); 6] = [("24h", "24h"), ("7d", "7 dias"), ("30d", "30 dias"), ("90d", "90 dias"), ("all", "Tudo"), ("custom", "Personalizado")];
    const GRANS: [(&str, &str); 4] = [("hour", "Hora"), ("day", "Dia"), ("week", "Semana"), ("month", "Mês")];
    view! {
        <div class="filters">
            <div class="f-group" role="group" aria-label="Contas">
                <span class="f-label">"Contas"</span>
                <button class="chip-btn" class:on=move || f.accounts.with(|a| a.is_empty()) on:click=move |_| f.accounts.set(vec![])>
                    "Todas"
                </button>
                <For each=move || ctx.accounts.get() key=|a| (a.id.clone(), a.color.clone()) let:a>
                    {
                        let id = a.id.clone();
                        let id2 = a.id.clone();
                        view! {
                            <button
                                class="chip-btn"
                                class:on=move || f.accounts.with(|s| s.contains(&id))
                                on:click=move |_| toggle_acc(id2.clone())
                            >
                                <Dot color=a.color.clone() />
                                {a.name.clone()}
                            </button>
                        }
                    }
                </For>
            </div>
            <div class="f-group">
                <label class="f-sel">
                    <span class="f-label">"Projeto"</span>
                    <select on:change=move |e| f.project.set(event_target_value(&e)) prop:value=move || f.project.get()>
                        <option value="">"Todos"</option>
                        {move || {
                            facets
                                .get()
                                .projects
                                .into_iter()
                                .take(200)
                                .map(|p| {
                                    let label = format!("{}  ·  {}", fmt::base(&p.value), fmt::compact_u(p.total));
                                    view! { <option value=p.value.clone() title=p.value.clone()>{label}</option> }
                                })
                                .collect_view()
                        }}
                    </select>
                </label>
                <label class="f-sel">
                    <span class="f-label">"Modelo"</span>
                    <select on:change=move |e| f.model.set(event_target_value(&e)) prop:value=move || f.model.get()>
                        <option value="">"Todos"</option>
                        {move || {
                            facets
                                .get()
                                .models
                                .into_iter()
                                .map(|m| view! { <option value=m.value.clone()>{format!("{}  ·  {}", fmt::model(&m.value), fmt::compact_u(m.total))}</option> })
                                .collect_view()
                        }}
                    </select>
                </label>
            </div>
            <div class="f-group">
                <span class="f-label">"Período"</span>
                <div class="seg">
                    {PERIODS
                        .iter()
                        .map(|(v, l)| {
                            let v = v.to_string();
                            let v2 = v.clone();
                            view! {
                                <button class:on=move || f.period.get() == v on:click=move |_| set_period(v2.clone())>
                                    {*l}
                                </button>
                            }
                        })
                        .collect_view()}
                </div>
                <Show when=move || f.period.get() == "custom">
                    <input type="date" class="date" prop:value=move || f.custom_from.get() on:change=move |e| f.custom_from.set(event_target_value(&e)) />
                    <span class="muted">"até"</span>
                    <input type="date" class="date" prop:value=move || f.custom_to.get() on:change=move |e| f.custom_to.set(event_target_value(&e)) />
                </Show>
            </div>
            <div class="f-group">
                <span class="f-label">"Granularidade"</span>
                <div class="seg">
                    {GRANS
                        .iter()
                        .map(|(v, l)| {
                            let v = v.to_string();
                            let v2 = v.clone();
                            view! {
                                <button class:on=move || f.gran.get() == v on:click=move |_| f.gran.set(v2.clone())>
                                    {*l}
                                </button>
                            }
                        })
                        .collect_view()}
                </div>
            </div>
        </div>
    }
}

/// Um KPI (número grande + rótulo).
#[component]
fn Kpi(#[prop(into)] label: String, #[prop(into)] value: String, #[prop(optional, into)] sub: Option<String>, #[prop(optional, into)] tip: Option<String>, #[prop(optional, into)] swatch: Option<String>) -> impl IntoView {
    view! {
        <div class="kpi" title=tip.unwrap_or_default()>
            <div class="kpi-label">
                {swatch.map(|s| view! { <span class=format!("leg-sw {s}")></span> })}
                {label}
            </div>
            <div class="kpi-value">{value}</div>
            {sub.map(|s| view! { <div class="kpi-sub muted small">{s}</div> })}
        </div>
    }
}

#[component]
fn Kpis(r: Report) -> impl IntoView {
    let t = r.total.tokens;
    let tip_exact = |v: u64| format!("{} tokens", fmt::int(v));
    view! {
        <div class="kpis">
            <div class="kpi hero" title=tip_exact(t.total())>
                <div class="kpi-label">"Total de tokens"</div>
                <div class="kpi-value">{fmt::compact_u(t.total())}</div>
                <div class="kpi-sub muted small">{format!("{} sem leitura de cache", fmt::compact_u(t.total() - t.cache_read))}</div>
            </div>
            <Kpi label="Entrada" value=fmt::compact_u(t.input) tip=tip_exact(t.input) swatch="s1" />
            <Kpi label="Saída" value=fmt::compact_u(t.output) tip=format!("{} (inclui o thinking)", tip_exact(t.output)) swatch="s2" />
            <Kpi label="Thinking" value=fmt::compact_u(t.thinking) tip=tip_exact(t.thinking) swatch="s3" />
            <Kpi label="Cache write 5m" value=fmt::compact_u(t.cache_write_5m) tip=tip_exact(t.cache_write_5m) swatch="s4" />
            <Kpi label="Cache write 1h" value=fmt::compact_u(t.cache_write_1h) tip=tip_exact(t.cache_write_1h) swatch="s5" />
            <Kpi label="Cache read" value=fmt::compact_u(t.cache_read) tip=tip_exact(t.cache_read) swatch="s6" />
            <Kpi label="Requisições" value=fmt::int(r.total.requests) />
            <Kpi label="Conversas" value=fmt::int(r.sessions as u64) />
            <Kpi label="Acerto de cache" value=fmt::ratio(r.cache_hit_ratio) tip="cache read ÷ (entrada + cache read + cache write)" />
            <Kpi
                label="Custo equivalente API"
                value=fmt::usd(r.total.cost_usd)
                sub="só referência"
                tip="Preço de API por token (pricing.toml). A assinatura não cobra por token: serve só para comparar o volume."
            />
            <Kpi label="Buscas / fetches web" value=format!("{} / {}", fmt::int(r.web_search), fmt::int(r.web_fetch)) />
        </div>
    }
}

#[component]
fn AveragesPanel(r: Report, on_session: Arc<dyn Fn(String) + Send + Sync>) -> impl IntoView {
    let a = r.averages.clone();
    let item = |label: &'static str, v: f64, tip: &'static str| {
        view! {
            <div class="avg" title=tip>
                <span class="muted small">{label}</span>
                <strong>{fmt::compact(v)}</strong>
            </div>
        }
    };
    let peak_session = r.peaks.session.clone().map(|(id, v)| {
        let title = r.sessions_info.get(&id).map(|i| i.title.clone()).unwrap_or_else(|| id.clone());
        let f = on_session.clone();
        view! {
            <div class="avg wide link" title="Abrir a conversa" on:click=move |_| f(id.clone())>
                <span class="muted small">"Maior conversa"</span>
                <strong class="ellipsis">{format!("{} · {}", fmt::compact_u(v), title)}</strong>
            </div>
        }
    });
    view! {
        <div class="avgs">
            {item("Por hora ativa", a.per_active_hour, "Total ÷ horas com algum uso")}
            {item("Por hora corrida", a.per_elapsed_hour, "Total ÷ horas do período")}
            {item("Por dia ativo", a.per_active_day, "Total ÷ dias com algum uso")}
            {item("Por dia corrido", a.per_calendar_day, "Total ÷ dias do período")}
            {item("Por semana", a.per_week, "Total ÷ semanas do período")}
            {item("Por requisição", a.per_request, "Total ÷ chamadas à API")}
            {item("Por conversa", a.per_session, "Total ÷ conversas")}
            <div class="avg">
                <span class="muted small">"Horas / dias ativos"</span>
                <strong>{format!("{} h / {} d", a.active_hours, a.active_days)}</strong>
            </div>
            {r.peaks
                .hour
                .clone()
                .map(|(l, v)| {
                    view! {
                        <div class="avg">
                            <span class="muted small">"Hora de pico"</span>
                            <strong>{format!("{} · {}", tables::peak_label(&l), fmt::compact_u(v))}</strong>
                        </div>
                    }
                })}
            {r.peaks
                .day
                .clone()
                .map(|(l, v)| {
                    view! {
                        <div class="avg">
                            <span class="muted small">"Dia de pico"</span>
                            <strong>{format!("{} · {}", tables::peak_label(&l), fmt::compact_u(v))}</strong>
                        </div>
                    }
                })}
            {peak_session}
        </div>
    }
}

/// Resumo dos blocos de 5h ativos.
fn active_blocks(r: &Report, ctx: AppCtx) -> impl IntoView {
    let act: Vec<Block> = r.blocks.iter().filter(|b| b.active).cloned().collect();
    if act.is_empty() {
        return view! { <p class="muted small">"Nenhum bloco de 5h ativo agora."</p> }.into_any();
    }
    act.into_iter()
        .map(|b| {
            let name = ctx.account(&b.account).map(|a| a.name).unwrap_or_else(|| b.account.clone());
            view! {
                <div class="block-now">
                    <Dot color=ctx.color_of(&b.account) />
                    <strong>{name}</strong>
                    <span>{format!("bloco ativo {}–{}", fmt::time(b.start), fmt::time(b.end))}</span>
                    <span class="chip">{format!("{} tokens", fmt::compact_u(b.sum.tokens.total()))}</span>
                    <span class="chip">{format!("{}/min", fmt::compact(b.burn_per_min))}</span>
                    {b.projected_total.map(|p| view! { <span class="chip">{format!("projeção {}", fmt::compact_u(p))}</span> })}
                </div>
            }
        })
        .collect_view()
        .into_any()
}

#[component]
pub fn Dashboard() -> impl IntoView {
    let ctx = AppCtx::get();
    let hub = Hub::get();
    let tip = Tip(RwSignal::new(None));
    provide_context(tip);
    let filters = Filters::new();
    let report = RwSignal::new(None::<Report>);
    let loading = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let compare = RwSignal::new(Vec::<CompareRow>::new());
    let history = RwSignal::new(Vec::<SnapPoint>::new());
    let facets = RwSignal::new(Facets::default());
    let thresholds = RwSignal::new(vec![50u8, 75, 90]);
    let hidden = RwSignal::new([false; 6]);
    let seq = StoredValue::new(0u32);

    // Relatório principal: filtros + granularidade + reindexações.
    Effect::new(move |_| {
        hub.data_tick.track();
        let f = filters.to_filter();
        let g = filters.gran.get();
        let n = seq.get_value() + 1;
        seq.set_value(n);
        loading.set(true);
        spawn_local(async move {
            let r = api::report(&f, &g).await;
            if seq.get_value() != n {
                return; // resposta de um filtro antigo
            }
            match r {
                Ok(r) => {
                    report.set(Some(r));
                    error.set(None);
                }
                Err(e) => error.set(Some(e)),
            }
            loading.set(false);
        });
    });
    // Comparação: contas + período.
    Effect::new(move |_| {
        hub.data_tick.track();
        let accs = Filters::accounts_opt(filters.accounts.get());
        let (p, fr, to) = filters.period_args();
        spawn_local(async move {
            if let Ok(c) = api::compare(accs, &p, fr, to).await {
                compare.set(c);
            }
        });
    });
    // Histórico dos limites: contas + período + novos snapshots.
    Effect::new(move |_| {
        hub.limits_tick.track();
        hub.data_tick.track();
        let accs = Filters::accounts_opt(filters.accounts.get());
        let (p, fr, to) = filters.period_args();
        spawn_local(async move {
            if let Ok(h) = api::limit_history(accs, &p, fr, to).await {
                history.set(h);
            }
        });
    });
    // Opções dos filtros.
    Effect::new(move |_| {
        hub.data_tick.track();
        let accs = Filters::accounts_opt(filters.accounts.get());
        spawn_local(async move {
            if let Ok(f) = api::facets(accs).await {
                facets.set(f);
            }
        });
    });
    spawn_local(async move {
        if let Ok(p) = api::get_prefs().await {
            thresholds.set(p.thresholds);
        }
    });

    // Abrir uma conversa da tabela numa aba de chat.
    let open_session: Arc<dyn Fn(String) + Send + Sync> = Arc::new(move |id: String| {
        let info = report.with_untracked(|r| r.as_ref().and_then(|r| r.sessions_info.get(&id).cloned()));
        match info {
            Some(SessionInfo { account, path: Some(path), cwd: Some(cwd), title, .. }) => {
                ctx.open(TabKind::Chat(ChatTarget { account, project: cwd, session: Some(SessionRef { id, path, title }) }));
            }
            _ => ctx.error("Não encontrei o arquivo desta conversa (pode ter sido apagada)."),
        }
    });
    let pick_project: Arc<dyn Fn(String) + Send + Sync> = Arc::new(move |p: String| filters.project.set(p));
    let pick_model: Arc<dyn Fn(String) + Send + Sync> = Arc::new(move |m: String| filters.model.set(m));

    let series = Signal::derive(move || report.with(|r| r.as_ref().map(|r| r.series.clone()).unwrap_or_default()));
    let blocks = Signal::derive(move || report.with(|r| r.as_ref().map(|r| r.blocks.clone()).unwrap_or_default()));
    let heat = Signal::derive(move || report.with(|r| r.as_ref().map(|r| r.heatmap.clone()).unwrap_or_default()));
    let gran = Signal::derive(move || report.with(|r| r.as_ref().map(|r| r.granularity.clone())).unwrap_or_else(|| filters.gran.get()));
    let hist_range = Signal::derive(move || {
        let now = js_sys::Date::now();
        report.with(|r| match r {
            Some(r) => (r.from.map(|f| f as f64 * 1000.0), (r.to as f64 * 1000.0).min(now)),
            None => (None, now),
        })
    });

    let reindex = move |_| {
        spawn_local(async move {
            match api::reindex().await {
                Ok(()) => {
                    hub.status.update(|s| s.indexing = true);
                    ctx.info("Reindexando as conversas…");
                }
                Err(e) => ctx.error(e),
            }
        });
    };

    let (op1, op2, op3) = (open_session.clone(), pick_project.clone(), pick_model.clone());
    view! {
        <div class="page dash">
            <header class="page-head">
                <div>
                    <h2>"Consumo"</h2>
                    <p class="muted small">
                        {move || {
                            let s = hub.status.get();
                            if s.indexing {
                                "Indexando conversas…".to_string()
                            } else if s.last_run_ms > 0 {
                                format!(
                                    "Índice: {} eventos · atualizado {}{}",
                                    fmt::int(s.total_events.max(0) as u64),
                                    crate::util::age_ms(s.last_run_ms),
                                    s.last_error.map(|e| format!(" · erro: {e}")).unwrap_or_default()
                                )
                            } else {
                                "Índice ainda não carregado.".to_string()
                            }
                        }}
                    </p>
                </div>
                <div class="row">
                    {move || loading.get().then(|| view! { <span class="spinner" title="Carregando"></span> })}
                    <button class="btn ghost sm" on:click=reindex disabled=move || hub.status.get().indexing>
                        "Reindexar"
                    </button>
                </div>
            </header>

            <LimitCards />

            <FilterBar filters=filters facets=facets />

            {move || error.get().map(|e| view! { <div class="banner error">{e}</div> })}

            {move || {
                let op1 = op1.clone();
                let op2 = op2.clone();
                let op3 = op3.clone();
                report
                    .get()
                    .map(|r| {
                        let more = |k: &str, shown: usize| r.counts.get(k).copied().unwrap_or(shown).saturating_sub(shown);
                        let projects: Vec<RankRow> = r
                            .by_project
                            .iter()
                            .take(25)
                            .map(|(p, s)| RankRow {
                                key: p.clone(),
                                label: fmt::base(p),
                                sub: Some(p.clone()),
                                color: None,
                                sum: s.clone(),
                                tip: Some("Filtrar por este projeto".into()),
                            })
                            .collect();
                        let more_p = more("projects", projects.len());
                        let models: Vec<RankRow> = r
                            .by_model
                            .iter()
                            .map(|(m, s)| RankRow { key: m.clone(), label: fmt::model(m), sub: Some(m.clone()), color: None, sum: s.clone(), tip: Some("Filtrar por este modelo".into()) })
                            .collect();
                        let sessions: Vec<RankRow> = r
                            .by_session
                            .iter()
                            .take(25)
                            .map(|(id, s)| {
                                let info = r.sessions_info.get(id);
                                RankRow {
                                    key: id.clone(),
                                    label: info.map(|i| i.title.clone()).unwrap_or_else(|| id.clone()),
                                    sub: info.and_then(|i| i.cwd.as_deref().map(fmt::base)).map(|p| {
                                        let upd = info.and_then(|i| i.updated.as_deref()).map(|u| format!(" · {}", crate::util::rel_time(Some(u)))).unwrap_or_default();
                                        format!("{p}{upd}")
                                    }),
                                    color: info.map(|i| ctx.color_of(&i.account)),
                                    sum: s.clone(),
                                    tip: Some("Abrir a conversa numa aba".into()),
                                }
                            })
                            .collect();
                        let more_s = more("sessions", sessions.len());
                        let accounts: Vec<RankRow> = r
                            .by_account
                            .iter()
                            .map(|(a, s)| RankRow {
                                key: a.clone(),
                                label: ctx.account(a).map(|x| x.name).unwrap_or_else(|| a.clone()),
                                sub: None,
                                color: Some(ctx.color_of(a)),
                                sum: s.clone(),
                                tip: None,
                            })
                            .collect();
                        view! {
                            <Kpis r=r.clone() />
                            <section class="panel">
                                <h3>"Médias e picos"</h3>
                                <AveragesPanel r=r.clone() on_session=op1.clone() />
                            </section>
                            <section class="panel">
                                <div class="panel-head">
                                    <h3>"Tokens por período"</h3>
                                    <span class="muted small">"Clique na legenda para esconder um tipo"</span>
                                </div>
                                <StackedTokens buckets=series gran=gran hidden=hidden />
                            </section>
                            <div class="grid2">
                                <section class="panel">
                                    <div class="panel-head">
                                        <h3>"Blocos de 5h"</h3>
                                        <span class="muted small">"Reconstruídos a partir das mensagens"</span>
                                    </div>
                                    {active_blocks(&r, ctx)}
                                    <BlocksChart blocks=blocks />
                                </section>
                                <section class="panel">
                                    <div class="panel-head">
                                        <h3>"Uso por dia e hora"</h3>
                                    </div>
                                    <Heatmap data=heat />
                                </section>
                            </div>
                            {(accounts.len() > 1).then(|| view! {
                                <section class="panel">
                                    <h3>"Por conta"</h3>
                                    <RankTable rows=accounts name_col="Conta" />
                                </section>
                            })}
                            <div class="grid2">
                                <section class="panel">
                                    <h3>"Projetos"</h3>
                                    <RankTable rows=projects name_col="Projeto" on_pick=op2.clone() more=more_p />
                                </section>
                                <section class="panel">
                                    <h3>"Modelos"</h3>
                                    <RankTable rows=models name_col="Modelo" on_pick=op3.clone() />
                                </section>
                                <section class="panel">
                                    <h3>"Conversas"</h3>
                                    <RankTable rows=sessions name_col="Conversa" on_pick=op1.clone() more=more_s />
                                </section>
                                <section class="panel">
                                    <h3>"Ferramentas"</h3>
                                    <ToolsTable tools=r.tools.clone() />
                                </section>
                            </div>
                        }
                    })
            }}

            <section class="panel">
                <div class="panel-head">
                    <h3>"Limites ao longo do tempo"</h3>
                    <span class="muted small">"Linha contínua: 5h · tracejada: semanal · verticais: resets"</span>
                </div>
                <LimitHistory points=history range=hist_range thresholds=thresholds />
            </section>

            <section class="panel">
                <div class="panel-head">
                    <h3>"Comparação entre contas"</h3>
                    <span class="muted small">"Contas escolhidas no filtro (todas, se nenhuma) e o Total"</span>
                </div>
                {move || view! { <CompareTable rows=compare.get() /> }}
            </section>

            <section class="panel">
                <h3>"Exportar e alertas"</h3>
                <div class="grid2 settings">
                    <settings::ExportPanel filters=filters />
                    <settings::AlertsPanel />
                </div>
            </section>

            <TooltipLayer />
        </div>
    }
}

use limits::LimitCards;
