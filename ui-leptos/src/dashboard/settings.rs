//! Exportação (CSV/JSON) e preferências de alerta/notificação.

use super::api;
use super::types::Prefs;
use super::Filters;
use crate::app::AppCtx;
use leptos::prelude::*;
use leptos::task::spawn_local;

const TABLES: [(&str, &str); 7] = [
    ("series", "Série (granularidade escolhida)"),
    ("projects", "Por projeto"),
    ("models", "Por modelo"),
    ("sessions", "Por conversa"),
    ("blocks", "Blocos de 5h"),
    ("accounts", "Por conta"),
    ("tools", "Ferramentas"),
];

/// Exporta a tabela escolhida com os filtros atuais.
#[component]
pub fn ExportPanel(filters: Filters) -> impl IntoView {
    let ctx = AppCtx::get();
    let table = RwSignal::new("series".to_string());
    let format = RwSignal::new("csv".to_string());
    let path = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let last = RwSignal::new(None::<String>);
    let run = move |_| {
        let f = filters.to_filter_untracked();
        let g = filters.gran.get_untracked();
        let (t, fm) = (table.get_untracked(), format.get_untracked());
        let p = Some(path.get_untracked()).filter(|p| !p.trim().is_empty());
        busy.set(true);
        spawn_local(async move {
            match api::export(&f, &g, &t, &fm, p).await {
                Ok(out) => {
                    ctx.info(format!("Exportado: {out}"));
                    last.set(Some(out));
                }
                Err(e) => ctx.error(format!("Exportar: {e}")),
            }
            busy.set(false);
        });
    };
    view! {
        <div class="settings-block">
            <h4>"Exportar"</h4>
            <p class="muted small">"Usa os filtros atuais (contas, projeto, modelo, período e granularidade)."</p>
            <div class="form-row">
                <label>
                    <span class="small muted">"Tabela"</span>
                    <select on:change=move |e| table.set(event_target_value(&e)) prop:value=move || table.get()>
                        {TABLES.iter().map(|(v, l)| view! { <option value=*v>{*l}</option> }).collect_view()}
                    </select>
                </label>
                <label>
                    <span class="small muted">"Formato"</span>
                    <select on:change=move |e| format.set(event_target_value(&e)) prop:value=move || format.get()>
                        <option value="csv">"CSV"</option>
                        <option value="json">"JSON"</option>
                    </select>
                </label>
            </div>
            <label class="block">
                <span class="small muted">"Arquivo (vazio = pasta Downloads)"</span>
                <input
                    type="text"
                    placeholder="C:\\Users\\voce\\Downloads\\consumo.csv"
                    prop:value=move || path.get()
                    on:input=move |e| path.set(event_target_value(&e))
                />
            </label>
            <div class="row">
                <button class="btn sm" disabled=move || busy.get() on:click=run>
                    {move || if busy.get() { "Exportando…" } else { "Exportar" }}
                </button>
                {move || {
                    last.get()
                        .map(|p| {
                            let p2 = p.clone();
                            view! {
                                <button
                                    class="btn ghost sm"
                                    title=p
                                    on:click=move |_| {
                                        let p = p2.clone();
                                        spawn_local(async move {
                                            let _ = crate::api::reveal_path(&p).await;
                                        });
                                    }
                                >
                                    "Mostrar na pasta"
                                </button>
                            }
                        })
                }}
            </div>
        </div>
    }
}

/// Limiares de alerta e liga/desliga das notificações.
#[component]
pub fn AlertsPanel() -> impl IntoView {
    let ctx = AppCtx::get();
    let prefs = RwSignal::new(None::<Prefs>);
    let text = RwSignal::new(String::new());
    spawn_local(async move {
        match api::get_prefs().await {
            Ok(p) => {
                text.set(p.thresholds.iter().map(|t| t.to_string()).collect::<Vec<_>>().join(", "));
                prefs.set(Some(p));
            }
            Err(e) => ctx.error(format!("Preferências: {e}")),
        }
    });
    let save_thresholds = move |_| {
        let parsed: Result<Vec<u8>, _> = text
            .get_untracked()
            .split([',', ';', ' '])
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.trim().trim_end_matches('%').parse::<u8>())
            .collect();
        let Ok(t) = parsed else {
            ctx.error("Limiares: use números de 1 a 100 separados por vírgula.");
            return;
        };
        spawn_local(async move {
            match api::set_thresholds(&t).await {
                Ok(p) => {
                    text.set(p.thresholds.iter().map(|t| t.to_string()).collect::<Vec<_>>().join(", "));
                    prefs.set(Some(p));
                    ctx.info("Limiares de alerta salvos.");
                }
                Err(e) => ctx.error(format!("Limiares: {e}")),
            }
        });
    };
    let toggle = move |which: &'static str, on: bool| {
        spawn_local(async move {
            let r = match which {
                "limits" => api::set_prefs(Some(on), None, None).await,
                "done" => api::set_prefs(None, Some(on), None).await,
                _ => api::set_prefs(None, None, Some(on)).await,
            };
            match r {
                Ok(p) => prefs.set(Some(p)),
                Err(e) => ctx.error(format!("Notificações: {e}")),
            }
        });
    };
    let check = move |which: &'static str, label: &'static str| {
        let get = move || {
            prefs.with(|p| {
                p.as_ref().is_some_and(|p| match which {
                    "limits" => p.notify_limits,
                    "done" => p.notify_done,
                    _ => p.notify_permission,
                })
            })
        };
        view! {
            <label class="check">
                <input type="checkbox" prop:checked=get on:change=move |e| toggle(which, event_target_checked(&e)) />
                {label}
            </label>
        }
    };
    view! {
        <div class="settings-block">
            <h4>"Alertas e notificações"</h4>
            <label class="block">
                <span class="small muted">"Limiares de alerta (% da janela de 5h e das semanais)"</span>
                <div class="row">
                    <input type="text" prop:value=move || text.get() on:input=move |e| text.set(event_target_value(&e)) />
                    <button class="btn sm" on:click=save_thresholds>"Salvar"</button>
                </div>
            </label>
            <p class="muted small">"Cada limiar avisa uma vez por janela. Chegar a 100% também avisa."</p>
            {check("limits", "Notificar limites de uso")}
            {check("done", "Notificar resposta pronta (app em segundo plano)")}
            {check("permission", "Notificar aprovação pendente (app em segundo plano)")}
            <div class="row">
                <button
                    class="btn ghost sm"
                    on:click=move |_| {
                        spawn_local(async move {
                            if let Err(e) = api::test_notification().await {
                                ctx.error(e);
                            }
                        })
                    }
                >
                    "Testar notificação"
                </button>
            </div>
        </div>
    }
}
