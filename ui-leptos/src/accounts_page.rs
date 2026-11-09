//! Tela "Contas": adicionar, editar, remover, conta padrão, regras de pasta, overrides por
//! projeto, login ("Conectar conta"), status oficial e limites (5h/semanal/créditos).

use crate::api;
use crate::app::AppCtx;
use crate::types::*;
use crate::util::{age_ms, reset_in, Dot, PctBar};
use leptos::prelude::*;
use leptos::task::spawn_local;

fn lines(s: &str) -> Vec<String> {
    s.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect()
}

fn opt(s: &str) -> Option<String> {
    Some(s.trim().to_string()).filter(|s| !s.is_empty())
}

#[component]
pub fn AccountsPage() -> impl IntoView {
    let ctx = AppCtx::get();
    let adding = RwSignal::new(false);
    view! {
        <div class="page">
            <header class="page-head">
                <div>
                    <h2>"Contas"</h2>
                    <p class="muted small">
                        "Cada conta usa a própria pasta de configuração (CLAUDE_CONFIG_DIR), com login, histórico e plano separados."
                    </p>
                </div>
                <button class="btn" on:click=move |_| adding.update(|a| *a = !*a)>
                    {move || if adding.get() { "Cancelar" } else { "Adicionar conta" }}
                </button>
            </header>
            <Show when=move || adding.get()>
                <AddAccountForm on_done=Callback::new(move |_| adding.set(false)) />
            </Show>
            <div class="account-list">
                <For each=move || ctx.accounts.get() key=|a| format!("{:?}", a) let:a>
                    <AccountCard account=a />
                </For>
            </div>
            <RulesSection />
            <OverridesSection />
            {move || {
                ctx.config
                    .get()
                    .map(|c| {
                        view! {
                            <section class="section">
                                <h3>"Configuração"</h3>
                                <dl class="kv">
                                    <dt>"Arquivo"</dt>
                                    <dd><code>{c.config_path}</code></dd>
                                    <dt>"claude.exe"</dt>
                                    <dd>
                                        {match (c.claude_exe, c.claude_exe_error) {
                                            (Some(p), _) => view! { <code>{p}</code> }.into_any(),
                                            (None, e) => view! { <span class="err">{e.unwrap_or_default()}</span> }.into_any(),
                                        }}
                                    </dd>
                                </dl>
                            </section>
                        }
                    })
            }}
        </div>
    }
}

#[component]
fn AddAccountForm(on_done: Callback<()>) -> impl IntoView {
    let ctx = AppCtx::get();
    let id = RwSignal::new(String::new());
    let name = RwSignal::new(String::new());
    let color = RwSignal::new("#10b981".to_string());
    let dir = RwSignal::new(String::new());
    let prefixes = RwSignal::new(String::new());
    let copy_shared = RwSignal::new(true);
    // Plugins precisam ser **reinstalados**: `installed_plugins.json` guarda caminhos absolutos,
    // então copiar o arquivo não funcionaria. O `migrate` registra o marketplace e roda
    // `claude plugin install` de cada plugin habilitado nas settings da conta padrão.
    let install_plugins = RwSignal::new(true);
    let busy = RwSignal::new(false);
    let log = RwSignal::new(Vec::<String>::new());
    // Última linha de andamento (evento `migrate-progress` da criação desta conta).
    let step = RwSignal::new(String::new());
    let created = RwSignal::new(None::<String>);

    // Um ouvinte só para o formulário (o ouvinte do `listen` vale até o app fechar): mostra o
    // passo atual da criação desta conta, que o backend emite com `job = "add:<id>"`.
    api::listen::<MigrateProgress>(api::events::MIGRATE_PROGRESS, move |pr| {
        if pr.job.strip_prefix("add:") == Some(id.get_untracked().trim()) && !pr.done {
            step.set(pr.label);
        }
    });

    let submit = move |_| {
        let (i, n, c, d, p) = (id.get(), name.get(), color.get(), dir.get(), lines(&prefixes.get()));
        let (cs, ip) = (copy_shared.get(), install_plugins.get());
        let i = i.trim().to_string();
        if i.is_empty() {
            ctx.error("Informe o id da conta (letras, números, - ou _).");
            return;
        }
        busy.set(true);
        log.set(vec![]);
        step.set("preparando a pasta…".into());
        spawn_local(async move {
            match api::add_account(&i, opt(&n).as_deref(), Some(&c), &p, opt(&d).as_deref(), cs, ip).await {
                Ok(r) => {
                    ctx.info(format!("Conta '{}' criada em {}.", r.account.id, r.account.dir));
                    log.set(r.log);
                    created.set(Some(r.account.name.clone()));
                    ctx.reload_accounts();
                }
                Err(e) => ctx.error(e),
            }
            step.set(String::new());
            busy.set(false);
        });
    };

    view! {
        <section class="section form-card">
            <h3>"Nova conta"</h3>
            <div class="form-grid">
                <label>
                    "Id"
                    <input placeholder="ex.: cliente" prop:value=move || id.get() on:input=move |e| id.set(event_target_value(&e)) />
                </label>
                <label>
                    "Nome"
                    <input placeholder="ex.: Cliente X" prop:value=move || name.get() on:input=move |e| name.set(event_target_value(&e)) />
                </label>
                <label>
                    "Cor"
                    <input type="color" prop:value=move || color.get() on:input=move |e| color.set(event_target_value(&e)) />
                </label>
                <label>
                    "Pasta (opcional)"
                    <input
                        placeholder=move || format!("~/.claude-{}", if id.get().is_empty() { "<id>".into() } else { id.get() })
                        prop:value=move || dir.get()
                        on:input=move |e| dir.set(event_target_value(&e))
                    />
                </label>
                <label class="span2">
                    "Pastas de projeto desta conta (uma por linha)"
                    <textarea
                        rows="3"
                        placeholder="C:\\Users\\voce\\Desktop\\Cliente"
                        prop:value=move || prefixes.get()
                        on:input=move |e| prefixes.set(event_target_value(&e))
                    ></textarea>
                </label>
                <label class="check span2">
                    <input type="checkbox" prop:checked=move || copy_shared.get() on:change=move |e| copy_shared.set(event_target_checked(&e)) />
                    "Copiar da conta padrão: settings, commands, skills, agents e CLAUDE.md (só o que faltar)"
                </label>
                <label class="check span2">
                    <input type="checkbox" prop:checked=move || install_plugins.get() on:change=move |e| install_plugins.set(event_target_checked(&e)) />
                    "Reinstalar os plugins habilitados (registra o marketplace e roda “claude plugin install”; pode demorar e usa a internet)"
                </label>
            </div>
            <div class="row">
                <button class="btn" disabled=move || busy.get() on:click=submit>
                    {move || if busy.get() { "Criando…" } else { "Criar conta" }}
                </button>
                <Show when=move || !step.with(String::is_empty)>
                    <span class="muted small">
                        <span class="spinner"></span>
                        {move || step.get()}
                    </span>
                </Show>
                <Show when=move || created.get().is_none() && !busy.get()>
                    <span class="muted small">"Depois, use “Conectar conta” para fazer o login."</span>
                </Show>
            </div>
            // O log fica visível depois de criar (é onde aparece o resultado de cada plugin).
            <Show when=move || !log.with(|l| l.is_empty())>
                <ul class="log">{move || log.get().into_iter().map(|l| view! { <li>{l}</li> }).collect_view()}</ul>
            </Show>
            {move || {
                created
                    .get()
                    .map(|n| {
                        view! {
                            <div class="row">
                                <div class="sys info grow">{format!("Conta “{n}” pronta. Falta o login: use “Conectar conta” no cartão dela.")}</div>
                                <button class="btn ghost" on:click=move |_| on_done.run(())>"Fechar"</button>
                            </div>
                        }
                    })
            }}
        </section>
    }
}

#[component]
fn AccountCard(account: AccountView) -> impl IntoView {
    let ctx = AppCtx::get();
    let editing = RwSignal::new(false);
    let confirm_remove = RwSignal::new(false);
    let status_json = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let a = account.clone();
    let id = StoredValue::new(a.id.clone());

    let login = move |_| {
        let id = id.get_value();
        spawn_local(async move {
            match api::login_account(&id).await {
                Ok(()) => {
                    ctx.info("Login aberto numa janela do terminal. Conclua no navegador.");
                    ctx.reload_accounts();
                }
                Err(e) => ctx.error(e),
            }
        });
    };
    let status = move |_| {
        let id = id.get_value();
        busy.set(true);
        spawn_local(async move {
            match api::auth_status(&id).await {
                Ok(v) => status_json.set(Some(serde_json::to_string_pretty(&v).unwrap_or_default())),
                Err(e) => ctx.error(e),
            }
            busy.set(false);
        });
    };
    let make_default = move |_| {
        let id = id.get_value();
        spawn_local(async move {
            if let Err(e) = api::set_default_account(&id).await {
                ctx.error(e);
            }
        });
    };
    let remove = move |_| {
        let id = id.get_value();
        spawn_local(async move {
            match api::remove_account(&id).await {
                Ok(()) => ctx.info(format!("Conta '{id}' removida do app. A pasta foi mantida.")),
                Err(e) => ctx.error(e),
            }
        });
    };
    let dir = a.dir.clone();
    let reveal = move |_| {
        let dir = dir.clone();
        spawn_local(async move {
            if let Err(e) = api::reveal_path(&dir).await {
                ctx.error(e);
            }
        });
    };

    let limits_view = match a.limits.clone() {
        None => view! { <p class="muted small">"Sem dados de limite (o CLI grava ao usar a conta)."</p> }.into_any(),
        Some(l) if l.other_identity => {
            view! { <p class="muted small">"O cache de limites é de outra conta. Abra uma conversa nesta conta para atualizar."</p> }.into_any()
        }
        Some(l) => {
            let age = age_ms(l.fetched_ms);
            view! {
                <div class="limit-rows">
                    {l
                        .windows
                        .iter()
                        .cloned()
                        .map(|w| {
                            view! {
                                <div class="limit-row" class:sev-warn=w.severity.as_deref().is_some_and(|s| s != "normal")>
                                    <span class="limit-label">{w.label.clone()}</span>
                                    <PctBar percent=w.percent />
                                    <span class="limit-pct">{format!("{:.0}%", w.percent)}</span>
                                    <span class="muted small">{reset_in(w.resets_at.as_deref())}</span>
                                </div>
                            }
                        })
                        .collect_view()}
                    {l
                        .extra
                        .clone()
                        .map(|e| {
                            let state = if e.enabled { "ativado".to_string() } else { format!("desativado ({})", e.disabled_reason.clone().unwrap_or_else(|| "-".into())) };
                            view! {
                                <div class="limit-row">
                                    <span class="limit-label">"Créditos extras"</span>
                                    <PctBar percent=e.percent />
                                    <span class="limit-pct">{format!("{:.0}%", e.percent)}</span>
                                    <span class="muted small">{format!("{:.2}/{:.2} {} · {state}", e.used, e.limit, e.currency)}</span>
                                </div>
                            }
                        })}
                    {(!l.breakdown.is_empty())
                        .then(|| {
                            let txt = l.breakdown.iter().map(|(n, p)| format!("{n} {p:.0}%")).collect::<Vec<_>>().join(" · ");
                            view! { <div class="muted small">{format!("Semana por superfície: {txt}")}</div> }
                        })}
                    <div class="muted small">{format!("atualizado {age}")}</div>
                </div>
            }
            .into_any()
        }
    };

    view! {
        <article class="account-card" style=format!("--acc:{}", a.color)>
            <div class="account-head">
                <Dot color=a.color.clone() />
                <h3>{a.name.clone()}</h3>
                <code class="muted">{a.id.clone()}</code>
                {a.is_default.then(|| view! { <span class="badge">"padrão"</span> })}
                {(!a.dir_exists).then(|| view! { <span class="badge warn">"pasta não existe"</span> })}
                {(a.dir_exists && !a.has_credentials && a.identity.is_none()).then(|| view! { <span class="badge warn">"sem login"</span> })}
                {a.login_in_progress.then(|| view! { <span class="badge">"login em andamento"</span> })}
            </div>
            <div class="account-body">
                <dl class="kv">
                    <dt>"Login"</dt>
                    <dd>{a.identity_label()}</dd>
                    <dt>"Pasta"</dt>
                    <dd>
                        <code>{a.dir.clone()}</code>
                        {a.dir_exists.then(|| view! { <button class="btn ghost xs" on:click=reveal.clone()>"abrir"</button> })}
                    </dd>
                    <dt>"Modelo padrão"</dt>
                    <dd>{a.default_model.clone().unwrap_or_else(|| "(do CLI)".into())}</dd>
                    <dt>"Pastas"</dt>
                    <dd>
                        {if a.rules.is_empty() {
                            view! {
                                <span class="muted">
                                    {if a.is_default { "todas sem regra (conta padrão)" } else { "nenhuma regra" }}
                                </span>
                            }
                                .into_any()
                        } else {
                            view! { <ul class="plain-list">{a.rules.iter().map(|r| view! { <li><code>{r.clone()}</code></li> }).collect_view()}</ul> }
                                .into_any()
                        }}
                    </dd>
                </dl>
                <div class="account-limits">{limits_view}</div>
            </div>
            <div class="row actions">
                <button class="btn" disabled=a.login_in_progress on:click=login>"Conectar conta"</button>
                <button class="btn ghost" disabled=move || busy.get() on:click=status>
                    {move || if busy.get() { "Consultando…" } else { "Status oficial" }}
                </button>
                <button class="btn ghost" on:click=move |_| editing.update(|e| *e = !*e)>
                    {move || if editing.get() { "Fechar edição" } else { "Editar" }}
                </button>
                {(!a.is_default).then(|| view! { <button class="btn ghost" on:click=make_default>"Tornar padrão"</button> })}
                {(!a.is_default)
                    .then(|| {
                        view! {
                            <Show
                                when=move || confirm_remove.get()
                                fallback=move || view! { <button class="btn ghost danger" on:click=move |_| confirm_remove.set(true)>"Remover"</button> }
                            >
                                <span class="confirm">
                                    "Remover do app? A pasta é mantida."
                                    <button class="btn danger sm" on:click=remove>"Sim, remover"</button>
                                    <button class="btn ghost sm" on:click=move |_| confirm_remove.set(false)>"Não"</button>
                                </span>
                            </Show>
                        }
                    })}
            </div>
            {move || {
                status_json
                    .get()
                    .map(|j| {
                        view! {
                            <div class="status-json">
                                <div class="row">
                                    <strong class="small">"claude auth status"</strong>
                                    <button class="btn ghost xs" on:click=move |_| status_json.set(None)>"fechar"</button>
                                </div>
                                <pre class="plain">{j}</pre>
                            </div>
                        }
                    })
            }}
            <Show when=move || editing.get()>
                <EditAccount account=account.clone() on_done=Callback::new(move |_| editing.set(false)) />
            </Show>
        </article>
    }
}

#[component]
fn EditAccount(account: AccountView, on_done: Callback<()>) -> impl IntoView {
    let ctx = AppCtx::get();
    let name = RwSignal::new(account.name.clone());
    let color = RwSignal::new(account.color.clone());
    let model = RwSignal::new(account.default_model.clone().unwrap_or_default());
    let prefixes = RwSignal::new(account.rules.join("\n"));
    let id = account.id.clone();
    let save = move |_| {
        let id = id.clone();
        let (n, c, m, p) = (name.get(), color.get(), model.get(), lines(&prefixes.get()));
        spawn_local(async move {
            match api::update_account(&id, Some(&n), Some(&c), Some(&m), Some(&p)).await {
                Ok(_) => {
                    ctx.info("Conta atualizada.");
                    on_done.run(());
                }
                Err(e) => ctx.error(e),
            }
        });
    };
    view! {
        <div class="form-card inner">
            <div class="form-grid">
                <label>
                    "Nome"
                    <input prop:value=move || name.get() on:input=move |e| name.set(event_target_value(&e)) />
                </label>
                <label>
                    "Cor"
                    <input type="color" prop:value=move || color.get() on:input=move |e| color.set(event_target_value(&e)) />
                </label>
                <label class="span2">
                    "Modelo padrão (vazio = o do CLI)"
                    <input placeholder="ex.: opus, sonnet" prop:value=move || model.get() on:input=move |e| model.set(event_target_value(&e)) />
                </label>
                <label class="span2">
                    "Pastas de projeto desta conta (uma por linha; substitui as regras atuais)"
                    <textarea rows="3" prop:value=move || prefixes.get() on:input=move |e| prefixes.set(event_target_value(&e))></textarea>
                </label>
            </div>
            <div class="row">
                <button class="btn" on:click=save>"Salvar"</button>
                <button class="btn ghost" on:click=move |_| on_done.run(())>"Cancelar"</button>
            </div>
        </div>
    }
}

/// Seletor de conta (`<select>`), ligado a um sinal com o id.
#[component]
fn AccountSelect(value: RwSignal<String>) -> impl IntoView {
    let ctx = AppCtx::get();
    view! {
        <select prop:value=move || value.get() on:change=move |e| value.set(event_target_value(&e))>
            {move || {
                ctx.accounts
                    .get()
                    .into_iter()
                    .map(|a| {
                        let id = a.id.clone();
                        view! { <option value=a.id.clone() selected=move || value.get() == id>{a.name.clone()}</option> }
                    })
                    .collect_view()
            }}
        </select>
    }
}

#[component]
fn RulesSection() -> impl IntoView {
    let ctx = AppCtx::get();
    let prefix = RwSignal::new(String::new());
    let account = RwSignal::new(String::new());
    Effect::new(move |_| {
        if account.with_untracked(|a| a.is_empty()) {
            if let Some(a) = ctx.accounts.with(|l| l.iter().find(|a| !a.is_default).or(l.first()).map(|a| a.id.clone())) {
                account.set(a);
            }
        }
    });
    let add = move |_| {
        let (p, a) = (prefix.get(), account.get());
        spawn_local(async move {
            match api::add_rule(&p, &a).await {
                Ok(()) => prefix.set(String::new()),
                Err(e) => ctx.error(e),
            }
        });
    };
    view! {
        <section class="section">
            <h3>"Regras de pasta"</h3>
            <p class="muted small">"Projetos dentro da pasta usam a conta indicada. Vence o prefixo mais longo; o override manual vence tudo."</p>
            <table class="table">
                <thead>
                    <tr>
                        <th>"Pasta"</th>
                        <th>"Conta"</th>
                        <th></th>
                    </tr>
                </thead>
                <tbody>
                    {move || {
                        let rules = ctx.config.get().map(|c| c.rules).unwrap_or_default();
                        if rules.is_empty() {
                            return view! { <tr><td colspan="3" class="muted">"Nenhuma regra: tudo vai para a conta padrão."</td></tr> }.into_any();
                        }
                        rules
                            .into_iter()
                            .map(|r| {
                                let p = r.prefix.clone();
                                view! {
                                    <tr>
                                        <td><code>{r.prefix.clone()}</code></td>
                                        <td>
                                            <Dot color=ctx.color_of(&r.account) />
                                            {r.account.clone()}
                                        </td>
                                        <td class="right">
                                            <button
                                                class="btn ghost xs danger"
                                                on:click=move |_| {
                                                    let p = p.clone();
                                                    spawn_local(async move {
                                                        if let Err(e) = api::remove_rule(&p).await {
                                                            ctx.error(e);
                                                        }
                                                    });
                                                }
                                            >
                                                "remover"
                                            </button>
                                        </td>
                                    </tr>
                                }
                            })
                            .collect_view()
                            .into_any()
                    }}
                </tbody>
            </table>
            <div class="row">
                <input class="grow" placeholder="C:\\caminho\\da\\pasta" prop:value=move || prefix.get() on:input=move |e| prefix.set(event_target_value(&e)) />
                <AccountSelect value=account />
                <button class="btn" on:click=add>"Adicionar regra"</button>
            </div>
        </section>
    }
}

#[component]
fn OverridesSection() -> impl IntoView {
    let ctx = AppCtx::get();
    let project = RwSignal::new(String::new());
    let account = RwSignal::new(String::new());
    Effect::new(move |_| {
        if account.with_untracked(|a| a.is_empty()) {
            if let Some(a) = ctx.accounts.with(|l| l.first().map(|a| a.id.clone())) {
                account.set(a);
            }
        }
    });
    let add = move |_| {
        let (p, a) = (project.get(), account.get());
        if p.trim().is_empty() {
            ctx.error("Informe a pasta do projeto.");
            return;
        }
        spawn_local(async move {
            match api::set_override(p.trim(), Some(&a)).await {
                Ok(()) => project.set(String::new()),
                Err(e) => ctx.error(e),
            }
        });
    };
    view! {
        <section class="section">
            <h3>"Overrides por projeto"</h3>
            <p class="muted small">"Força uma pasta exata a usar uma conta, ignorando as regras."</p>
            <table class="table">
                <tbody>
                    {move || {
                        let ov = ctx.config.get().map(|c| c.overrides).unwrap_or_default();
                        if ov.is_empty() {
                            return view! { <tr><td colspan="3" class="muted">"Nenhum override."</td></tr> }.into_any();
                        }
                        ov.into_iter()
                            .map(|(p, a)| {
                                let p2 = p.clone();
                                view! {
                                    <tr>
                                        <td><code>{p}</code></td>
                                        <td>
                                            <Dot color=ctx.color_of(&a) />
                                            {a}
                                        </td>
                                        <td class="right">
                                            <button
                                                class="btn ghost xs danger"
                                                on:click=move |_| {
                                                    let p = p2.clone();
                                                    spawn_local(async move {
                                                        if let Err(e) = api::set_override(&p, None).await {
                                                            ctx.error(e);
                                                        }
                                                    });
                                                }
                                            >
                                                "remover"
                                            </button>
                                        </td>
                                    </tr>
                                }
                            })
                            .collect_view()
                            .into_any()
                    }}
                </tbody>
            </table>
            <div class="row">
                <input class="grow" placeholder="C:\\pasta\\exata\\do\\projeto" prop:value=move || project.get() on:input=move |e| project.set(event_target_value(&e)) />
                <AccountSelect value=account />
                <button class="btn" on:click=add>"Definir"</button>
            </div>
        </section>
    }
}
