//! "Copiar histórico deste projeto para a conta X" (menu de contexto do projeto na sidebar).
//!
//! Usa `relay_core::migrate` no backend: `plan_project_copy` monta a prévia (as linhas vêm do
//! `Action::describe()`) e `apply_project_copy` executa. A cópia **nunca** sobrescreve nada no
//! destino e **nunca** apaga a origem; o original continua onde está.
//!
//! Como pode copiar centenas de MB, o andamento chega no evento `migrate-progress` (filtrado
//! pelo `job` desta operação). No fim, oferecemos gravar o override da conta para a pasta.

use crate::api;
use crate::app::AppCtx;
use crate::types::*;
use crate::util::{Dot, PctBar};
use leptos::prelude::*;
use leptos::task::spawn_local;

/// Projeto + conta de origem, para abrir o diálogo.
#[derive(Debug, Clone, PartialEq)]
pub struct CopyTarget {
    pub project: String,
    pub name: String,
    pub from: String,
}

/// "12,4 MB" / "840 KB".
fn mb(bytes: u64) -> String {
    if bytes < 1_048_576 {
        format!("{:.0} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.1} MB", bytes as f64 / 1_048_576.0).replace('.', ",")
    }
}

/// Em que passo o diálogo está.
#[derive(Clone, PartialEq)]
enum Step {
    /// Escolhendo a conta de destino.
    Choose,
    /// Resumo pronto, esperando a confirmação.
    Preview(CopyPlanView),
    /// Copiando (o progresso vem por evento).
    Running,
    /// Terminou: log + oferta de override.
    Done(Vec<String>),
}

#[component]
pub fn CopyProjectDialog(target: RwSignal<Option<CopyTarget>>) -> impl IntoView {
    let ctx = AppCtx::get();
    let to = RwSignal::new(String::new());
    let step = RwSignal::new(Step::Choose);
    let busy = RwSignal::new(false);
    let progress = RwSignal::new(None::<MigrateProgress>);
    // Identifica esta operação nos eventos `migrate-progress` (há um diálogo por vez, mas o
    // backend também emite o progresso da criação de conta com outro `job`).
    let job = StoredValue::new(format!("copy-{}", js_sys::Date::now() as u64));

    // Cada abertura do diálogo começa do zero, com a primeira conta diferente da origem.
    Effect::new(move |_| {
        if let Some(t) = target.get() {
            step.set(Step::Choose);
            progress.set(None);
            if let Some(a) = ctx.accounts.with_untracked(|l| l.iter().find(|a| a.id != t.from).map(|a| a.id.clone())) {
                to.set(a);
            }
        }
    });

    crate::api::listen::<MigrateProgress>(crate::api::events::MIGRATE_PROGRESS, move |p| {
        if p.job == job.get_value() {
            progress.set(Some(p));
        }
    });

    let close = move || {
        target.set(None);
        busy.set(false);
        progress.set(None);
    };

    let preview = move |_| {
        let (Some(t), dest) = (target.get_untracked(), to.get_untracked()) else { return };
        if dest.is_empty() || dest == t.from {
            ctx.error("Escolha uma conta de destino diferente da atual.");
            return;
        }
        busy.set(true);
        spawn_local(async move {
            match api::plan_project_copy(&t.project, &t.from, &dest).await {
                Ok(p) => step.set(Step::Preview(p)),
                Err(e) => ctx.error(format!("Prévia da cópia: {e}")),
            }
            let _ = busy.try_set(false);
        });
    };

    let run = move |_| {
        let (Some(t), dest) = (target.get_untracked(), to.get_untracked()) else { return };
        busy.set(true);
        step.set(Step::Running);
        spawn_local(async move {
            match api::apply_project_copy(&job.get_value(), &t.project, &t.from, &dest).await {
                Ok(log) => {
                    ctx.reload_tree();
                    step.set(Step::Done(log));
                }
                Err(e) => {
                    ctx.error(format!("Cópia: {e}"));
                    step.set(Step::Choose);
                }
            }
            let _ = busy.try_set(false);
        });
    };

    // Depois de copiar: fazer a pasta passar a pertencer à conta de destino.
    let set_override = move |_| {
        let (Some(t), dest) = (target.get_untracked(), to.get_untracked()) else { return };
        spawn_local(async move {
            match api::set_override(&t.project, Some(&dest)).await {
                Ok(()) => {
                    ctx.info(format!("'{}' agora usa a conta {dest}.", t.name));
                    ctx.reload_tree();
                    target.set(None);
                }
                Err(e) => ctx.error(e),
            }
        });
    };

    view! {
        {move || {
            target
                .get()
                .map(|t| {
                    let from_name = ctx.account(&t.from).map(|a| a.name).unwrap_or_else(|| t.from.clone());
                    view! {
                        <div class="modal-backdrop" on:click=move |_| close()>
                            <div class="modal wide" on:click=|e| e.stop_propagation()>
                                <h3>{format!("Copiar histórico de “{}”", t.name)}</h3>
                                <p class="muted small">
                                    {format!("De {from_name} para outra conta. O original continua onde está: nada é movido nem sobrescrito.")}
                                </p>
                                <div class="row">
                                    <span class="muted small">"Copiar para"</span>
                                    {move || view! { <Dot color=ctx.color_of(&to.get()) /> }}
                                    <select
                                        prop:value=move || to.get()
                                        disabled=move || !matches!(step.get(), Step::Choose)
                                        on:change=move |e| {
                                            to.set(event_target_value(&e));
                                            step.set(Step::Choose);
                                        }
                                    >
                                        {
                                            let from = t.from.clone();
                                            move || {
                                                ctx.accounts
                                                    .get()
                                                    .into_iter()
                                                    .filter(|a| a.id != from)
                                                    .map(|a| {
                                                        let id = a.id.clone();
                                                        view! { <option value=a.id.clone() selected=move || to.get() == id>{a.name.clone()}</option> }
                                                    })
                                                    .collect_view()
                                            }
                                        }
                                    </select>
                                    <Show when=move || matches!(step.get(), Step::Choose)>
                                        <button class="btn" disabled=move || busy.get() on:click=preview>
                                            {move || if busy.get() { "Calculando…" } else { "Ver o que será copiado" }}
                                        </button>
                                    </Show>
                                </div>
                                {move || match step.get() {
                                    Step::Choose => ().into_any(),
                                    Step::Preview(p) => {
                                        let empty = p.actions.is_empty();
                                        view! {
                                            <div class="copy-preview">
                                                {if empty {
                                                    view! { <div class="sys notice">"Nada a copiar: o destino já tem tudo deste projeto."</div> }.into_any()
                                                } else {
                                                    view! {
                                                        <p class="small">
                                                            {format!("{} conversa(s) · {} arquivo(s) · {}", p.sessions.len(), p.files, mb(p.bytes))}
                                                        </p>
                                                        <ul class="log">{p.actions.iter().map(|a| view! { <li>{a.clone()}</li> }).collect_view()}</ul>
                                                        {p
                                                            .already_there
                                                            .then(|| {
                                                                view! {
                                                                    <div class="sys notice">
                                                                        "O destino já tem conversas desta pasta. Só o que falta será copiado."
                                                                    </div>
                                                                }
                                                            })}
                                                    }
                                                        .into_any()
                                                }}
                                                <div class="row actions">
                                                    <button class="btn" disabled=empty on:click=run>"Copiar agora"</button>
                                                    <button class="btn ghost" on:click=move |_| close()>"Cancelar"</button>
                                                </div>
                                            </div>
                                        }
                                            .into_any()
                                    }
                                    Step::Running => {
                                        view! {
                                            <div class="copy-progress">
                                                {move || {
                                                    let p = progress.get().unwrap_or_default();
                                                    view! {
                                                        <PctBar percent=p.percent() />
                                                        <div class="small">
                                                            {if p.total_actions > 0 { format!("{}/{} · {}", p.action, p.total_actions, p.label) } else { p.label.clone() }}
                                                        </div>
                                                        <div class="muted small">
                                                            {format!("{} de {} arquivo(s) · {} de {}", p.files_done, p.files_total, mb(p.bytes_done), mb(p.bytes_total))}
                                                        </div>
                                                    }
                                                }}
                                                <div class="muted small">"Pode demorar: não feche o app."</div>
                                            </div>
                                        }
                                            .into_any()
                                    }
                                    Step::Done(log) => {
                                        let dest = ctx.account(&to.get()).map(|a| a.name).unwrap_or_else(|| to.get());
                                        view! {
                                            <div class="copy-done">
                                                <div class="sys info">{format!("Cópia concluída para {dest}.")}</div>
                                                <ul class="log">{log.iter().map(|l| view! { <li>{l.clone()}</li> }).collect_view()}</ul>
                                                <p class="small">
                                                    {format!("Quer que a pasta passe a usar {dest}? Isso grava um override manual; sem ele, o projeto continua na conta atual e a cópia fica só guardada.")}
                                                </p>
                                                <div class="row actions">
                                                    <button class="btn" on:click=set_override>{format!("Usar {dest} nesta pasta")}</button>
                                                    <button class="btn ghost" on:click=move |_| close()>"Deixar como está"</button>
                                                </div>
                                            </div>
                                        }
                                            .into_any()
                                    }
                                }}
                            </div>
                        </div>
                    }
                })
        }}
    }
}
