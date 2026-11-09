//! Barra lateral: contas (com cor) -> projetos colapsáveis -> conversas (título, data, badge).
//! Busca por título/prompt/pasta, "Nova conversa" por projeto, fixar/renomear/arquivar.
//!
//! Também mora aqui o botão **"Abrir pasta"** (seletor nativo -> aba de chat numa pasta ainda
//! sem histórico) e o menu de contexto do projeto, com **"copiar histórico para outra conta"**
//! (`relay_core::migrate`).

use crate::api;
use crate::app::AppCtx;
use crate::types::*;
use crate::util::{full_time, rel_time, Dot};
use leptos::ev;
use leptos::prelude::*;
use leptos::task::spawn_local;
use std::collections::HashSet;

mod copy_project;
mod open_folder;

use copy_project::{CopyProjectDialog, CopyTarget};
use open_folder::{OpenFolderDialog, PickFolderButton};

/// Pasta escolhida no seletor nativo, esperando a confirmação da conta.
/// Fica em contexto para o botão (no rodapé) e o cartão (no fim da sidebar) se falarem.
#[derive(Clone, Copy)]
struct FolderPick(RwSignal<Option<PickedFolder>>);

/// Projeto cujo histórico está sendo copiado para outra conta (menu de contexto).
#[derive(Clone, Copy)]
struct CopyPick(RwSignal<Option<CopyTarget>>);

/// Conversas mostradas por projeto antes do "mostrar mais".
const PAGE: usize = 8;

fn matches(q: &str, s: &SessionItem) -> bool {
    s.title.to_lowercase().contains(q) || s.first_prompt.as_deref().is_some_and(|p| p.to_lowercase().contains(q))
}

#[component]
pub fn Sidebar() -> impl IntoView {
    let ctx = AppCtx::get();
    let query = RwSignal::new(String::new());
    let show_archived = RwSignal::new(false);
    let collapsed_accounts = RwSignal::new(HashSet::<String>::new());
    let expanded = RwSignal::new(HashSet::<String>::new());
    let more = RwSignal::new(HashSet::<String>::new());
    // Diálogos da sidebar (um de cada por vez), compartilhados com as linhas de projeto.
    let folder_pick = FolderPick(RwSignal::new(None));
    let copy_pick = CopyPick(RwSignal::new(None));
    provide_context(folder_pick);
    provide_context(copy_pick);

    // Árvore filtrada pela busca e por arquivadas.
    let filtered = Memo::new(move |_| {
        let q = query.get().trim().to_lowercase();
        let archived = show_archived.get();
        ctx.tree.with(|tree| {
            tree.iter()
                .map(|acc| {
                    let projects = acc
                        .projects
                        .iter()
                        .filter_map(|p| {
                            let proj_hit = !q.is_empty() && (p.name.to_lowercase().contains(&q) || p.path.to_lowercase().contains(&q));
                            let sessions: Vec<SessionItem> = p
                                .sessions
                                .iter()
                                .filter(|s| archived || !s.archived)
                                .filter(|s| q.is_empty() || proj_hit || matches(&q, s))
                                .cloned()
                                .collect();
                            (q.is_empty() || !sessions.is_empty() || proj_hit).then(|| ProjectNode { sessions, ..p.clone() })
                        })
                        .collect();
                    AccountTree { projects, ..acc.clone() }
                })
                .collect::<Vec<_>>()
        })
    });

    let searching = move || !query.get().trim().is_empty();

    view! {
        <aside class="sidebar">
            <div class="sidebar-head">
                <div class="brand">
                    <span class="brand-mark"></span>
                    <span>"Relay"</span>
                </div>
                <ThemeToggle />
            </div>
            <div class="search">
                <input
                    type="search"
                    placeholder="Buscar conversas e projetos"
                    prop:value=move || query.get()
                    on:input=move |e| query.set(event_target_value(&e))
                    on:keydown=move |e: ev::KeyboardEvent| {
                        if e.key() == "Escape" {
                            query.set(String::new())
                        }
                    }
                />
            </div>
            <div class="tree">
                <Show when=move || ctx.tree_loading.get() && ctx.tree.with(|t| t.is_empty())>
                    <div class="muted small pad">"Lendo conversas…"</div>
                </Show>
                // Chaves finas: a seção da conta só é recriada se nome/cor mudarem, e cada projeto
                // só re-renderiza quando as conversas dele mudam (o watcher dispara com frequência).
                <For
                    each=move || filtered.with(|f| f.iter().map(|a| (a.account.clone(), a.name.clone(), a.color.clone(), a.is_default)).collect::<Vec<_>>())
                    key=|k| k.clone()
                    let:head
                >
                    {
                        let (acc_id, name, color, is_default) = head;
                        let id_for_projects = acc_id.clone();
                        let projects = Memo::new(move |_| {
                            filtered.with(|f| f.iter().find(|a| a.account == id_for_projects).map(|a| a.projects.clone()).unwrap_or_default())
                        });
                        let count = move || projects.with(|p| format!("{} · {}", p.len(), p.iter().map(|p| p.sessions.len()).sum::<usize>()));
                        let id_c = acc_id.clone();
                        let is_collapsed = move || collapsed_accounts.with(|c| c.contains(&id_c));
                        let id_t = acc_id.clone();
                        view! {
                            <section class="acc" style=format!("--acc:{color}")>
                                <button
                                    class="acc-head"
                                    on:click=move |_| {
                                        collapsed_accounts
                                            .update(|c| {
                                                if !c.remove(&id_t) {
                                                    c.insert(id_t.clone());
                                                }
                                            })
                                    }
                                >
                                    <span class="chev" class:open={
                                        let f = is_collapsed.clone();
                                        move || !f()
                                    }>"›"</span>
                                    <Dot color=color.clone() />
                                    <span class="acc-name">{name}</span>
                                    {is_default.then(|| view! { <span class="badge subtle">"padrão"</span> })}
                                    <span class="count">{count}</span>
                                </button>
                                <div class:hidden=is_collapsed>
                                    <For each=move || projects.get() key=|p| format!("{:?}", p) let:p>
                                        <ProjectRow
                                            account=acc_id.clone()
                                            project=p
                                            expanded=expanded
                                            more=more
                                            searching=Signal::derive(searching)
                                        />
                                    </For>
                                    <Show when=move || projects.with(|p| p.is_empty())>
                                        <div class="muted small pad">"Nenhuma conversa. Use “Abrir pasta” aqui embaixo para começar numa pasta."</div>
                                    </Show>
                                </div>
                            </section>
                        }
                    }
                </For>
            </div>
            // Rodapé em duas linhas: "Abrir pasta" ocupa a primeira sozinha (o texto não cabia
            // junto com os outros botões e quebrava a linha).
            <div class="sidebar-foot">
                <div class="foot-row">
                    <PickFolderButton picked=folder_pick.0 />
                </div>
                <div class="foot-row">
                    <label class="check small">
                        <input type="checkbox" prop:checked=move || show_archived.get() on:change=move |e| show_archived.set(event_target_checked(&e)) />
                        "arquivadas"
                    </label>
                    <div class="grow"></div>
                    <button class="btn ghost sm icon" title="Recarregar" on:click=move |_| ctx.reload_tree()>"⟳"</button>
                    <button class="btn ghost sm" on:click=move |_| { ctx.open(TabKind::Usage); }>"Consumo"</button>
                    <button class="btn ghost sm" on:click=move |_| { ctx.open(TabKind::Accounts); }>"Contas"</button>
                </div>
            </div>
            <OpenFolderDialog picked=folder_pick.0 />
            <CopyProjectDialog target=copy_pick.0 />
        </aside>
    }
}

#[component]
fn ThemeToggle() -> impl IntoView {
    let ctx = AppCtx::get();
    let label = move || match ctx.theme.get().as_str() {
        "light" => "☀",
        "dark" => "☾",
        _ => "◐",
    };
    let title = move || match ctx.theme.get().as_str() {
        "light" => "Tema claro (clique para escuro)",
        "dark" => "Tema escuro (clique para automático)",
        _ => "Tema automático (clique para claro)",
    };
    view! {
        <button
            class="btn ghost sm icon"
            title=title
            on:click=move |_| {
                let next = match ctx.theme.get_untracked().as_str() {
                    "auto" => "light",
                    "light" => "dark",
                    _ => "auto",
                };
                ctx.theme.set(next.into());
            }
        >
            {label}
        </button>
    }
}

#[component]
fn ProjectRow(
    account: String,
    project: ProjectNode,
    expanded: RwSignal<HashSet<String>>,
    more: RwSignal<HashSet<String>>,
    searching: Signal<bool>,
) -> impl IntoView {
    let ctx = AppCtx::get();
    let menu = RwSignal::new(false);
    let key = format!("{account}|{}", project.path);
    let (k1, k2, k3, k4) = (key.clone(), key.clone(), key.clone(), key.clone());
    let is_open = move || searching.get() || expanded.with(|e| e.contains(&k1));
    let is_open2 = is_open.clone();
    let total = project.sessions.len();
    let path = project.path.clone();
    let new_target = ChatTarget { account: account.clone(), project: project.path.clone(), session: None };
    let warn = (!project.also_in.is_empty()).then(|| {
        format!(
            "Esta pasta também tem histórico em: {}. Aqui aparecem só as conversas atribuídas a esta conta.",
            project.also_in.join(", ")
        )
    });
    let sessions = project.sessions.clone();
    let visible = move || {
        let all = searching.get() || more.with(|m| m.contains(&k3));
        sessions.iter().take(if all { usize::MAX } else { PAGE }).cloned().collect::<Vec<_>>()
    };
    // Menu de contexto do projeto (botão "⋯" e clique com o botão direito).
    let copy_pick = use_context::<CopyPick>().expect("CopyPick");
    // `StoredValue` para os fechos do menu ficarem `Copy` (o `Show` exige `Fn`).
    let copy_target = StoredValue::new(CopyTarget { project: project.path.clone(), name: project.name.clone(), from: account.clone() });
    let folder = StoredValue::new(project.path.clone());
    let is_manual = project.manual;
    view! {
        <div class="proj" class:menu-open=move || menu.get()>
            <div class="proj-head" title=path.clone() on:contextmenu=move |e: ev::MouseEvent| { e.prevent_default(); menu.set(true); }>
                <button
                    class="proj-toggle"
                    on:click=move |_| {
                        expanded
                            .update(|e| {
                                if !e.remove(&k2) {
                                    e.insert(k2.clone());
                                }
                            })
                    }
                >
                    <span class="chev" class:open=is_open>"›"</span>
                    <span class="proj-name">{project.name.clone()}</span>
                    {warn.map(|w| view! { <span class="warn-icon" title=w>"⚠"</span> })}
                    {project.override_account.as_ref().map(|_| view! { <span class="badge subtle" title="Conta definida manualmente para esta pasta">"manual"</span> })}
                    {(is_manual && total == 0).then(|| view! { <span class="badge subtle" title="Pasta aberta à mão, ainda sem conversa">"nova"</span> })}
                    <span class="count">{total}</span>
                </button>
                <button class="btn ghost xs icon" title="Mais ações (ou clique com o botão direito)" on:click=move |_| menu.update(|m| *m = !*m)>
                    "⋯"
                </button>
                <button
                    class="btn ghost xs icon"
                    title="Nova conversa neste projeto"
                    on:click=move |_| {
                        ctx.open(TabKind::Chat(new_target.clone()));
                    }
                >
                    "+"
                </button>
            </div>
            <Show when=move || menu.get()>
                <div class="proj-menu" on:mouseleave=move |_| menu.set(false)>
                    <button
                        on:click=move |_| {
                            menu.set(false);
                            copy_pick.0.set(Some(copy_target.get_value()));
                        }
                    >
                        "Copiar histórico para outra conta…"
                    </button>
                    <button
                        on:click=move |_| {
                            menu.set(false);
                            let p = folder.get_value();
                            spawn_local(async move {
                                if let Err(e) = api::reveal_path(&p).await {
                                    ctx.error(e);
                                }
                            });
                        }
                    >
                        "Abrir a pasta no Explorer"
                    </button>
                    {is_manual
                        .then(|| {
                            view! {
                                <button
                                    on:click=move |_| {
                                        menu.set(false);
                                        let p = folder.get_value();
                                        spawn_local(async move {
                                            match api::forget_folder(&p).await {
                                                Ok(()) => ctx.info("Pasta tirada da lista (as conversas ficam)."),
                                                Err(e) => ctx.error(e),
                                            }
                                        });
                                    }
                                >
                                    "Tirar da lista de pastas abertas"
                                </button>
                            }
                        })}
                </div>
            </Show>
            <Show when=move || is_open2()>
                <ul class="sessions">
                    {
                        let visible = visible.clone();
                        let path = path.clone();
                        move || visible().into_iter().map(|s| view! { <SessionRow session=s project=path.clone() /> }).collect_view()
                    }
                </ul>
                {
                    let k = k4.clone();
                    let k5 = k4.clone();
                    move || {
                        let shown = searching.get() || more.with(|m| m.contains(&k));
                        let k6 = k5.clone();
                        (total > PAGE && !shown)
                            .then(|| {
                                view! {
                                    <button class="more" on:click=move |_| more.update(|m| { m.insert(k6.clone()); })>
                                        {format!("mostrar mais {}", total - PAGE)}
                                    </button>
                                }
                            })
                    }
                }
            </Show>
        </div>
    }
}

#[component]
fn SessionRow(session: SessionItem, project: String) -> impl IntoView {
    let ctx = AppCtx::get();
    let editing = RwSignal::new(false);
    let s = session.clone();
    let open = move |_| {
        ctx.open(TabKind::Chat(ChatTarget {
            account: s.account.clone(),
            project: project.clone(),
            session: Some(SessionRef { id: s.id.clone(), path: s.path.clone(), title: s.title.clone() }),
        }));
    };
    let is_active = {
        let id = session.id.clone();
        move || {
            let Some(active) = ctx.active.get() else { return false };
            ctx.tabs.with(|t| {
                t.iter().any(|t| t.id == active && matches!(&t.kind, TabKind::Chat(c) if c.session.as_ref().is_some_and(|x| x.id == id)))
            })
        }
    };
    let act = move |what: &'static str, s: SessionItem| {
        spawn_local(async move {
            let r = match what {
                "pin" => api::pin_session(&s.account, &s.id, !s.pinned).await,
                "archive" => api::archive_session(&s.account, &s.id, !s.archived).await,
                _ => Ok(()),
            };
            if let Err(e) = r {
                ctx.error(e);
            }
        });
    };
    let (s_pin, s_arch, s_ren) = (session.clone(), session.clone(), session.clone());
    let tip = format!(
        "{}\n{} prompt(s) · {} resposta(s)\nCriada {} · atualizada {}",
        session.first_prompt.clone().unwrap_or_default(),
        session.prompts,
        session.assistant_messages,
        full_time(session.started.as_deref()),
        full_time(session.updated.as_deref())
    );
    view! {
        <li class="sess" class:active=is_active class:archived=session.archived>
            <Show
                when=move || editing.get()
                fallback={
                    let session = session.clone();
                    let open = open.clone();
                    move || {
                        let open = open.clone();
                        view! {
                            <button class="sess-main" title=tip.clone() on:click=open>
                                {session.pinned.then(|| view! { <span class="pin">"📌"</span> })}
                                <span class="sess-title">{session.title.clone()}</span>
                                <span class="sess-meta">
                                    <span class="sess-date">{rel_time(session.updated.as_deref())}</span>
                                    <span class="badge num" title="prompts">{session.prompts}</span>
                                </span>
                            </button>
                        }
                    }
                }
            >
                {
                    let s = s_ren.clone();
                    view! {
                        <input
                            class="rename"
                            value=s.custom_title.clone().unwrap_or_else(|| s.title.clone())
                            autofocus
                            on:keydown=move |e: ev::KeyboardEvent| {
                                match e.key().as_str() {
                                    "Enter" => {
                                        let v = event_target_value(&e);
                                        let s = s.clone();
                                        editing.set(false);
                                        spawn_local(async move {
                                            let t = v.trim().to_string();
                                            if let Err(err) = api::rename_session(&s.account, &s.id, (!t.is_empty()).then_some(t.as_str())).await {
                                                ctx.error(err);
                                            }
                                        });
                                    }
                                    "Escape" => editing.set(false),
                                    _ => {}
                                }
                            }
                            on:blur=move |_| editing.set(false)
                        />
                    }
                }
            </Show>
            <span class="sess-actions">
                <button class="btn ghost xs icon" title=if s_pin.pinned { "Desafixar" } else { "Fixar" } on:click=move |_| act("pin", s_pin.clone())>
                    {if s_pin.pinned { "◆" } else { "◇" }}
                </button>
                <button class="btn ghost xs icon" title="Renomear (Enter salva, vazio volta ao original)" on:click=move |_| editing.set(true)>
                    "✎"
                </button>
                <button class="btn ghost xs icon" title=if s_arch.archived { "Desarquivar" } else { "Arquivar" } on:click=move |_| act("archive", s_arch.clone())>
                    {if s_arch.archived { "↺" } else { "⌫" }}
                </button>
            </span>
        </li>
    }
}
