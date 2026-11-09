//! Layout principal: sidebar | área de abas | barra de status. Também guarda o estado global
//! ([`AppCtx`], disponível via `AppCtx::get()` em qualquer componente) e liga os eventos do backend.

use crate::accounts_page::AccountsPage;
use crate::api;
use crate::chat::subagent::SubagentView;
use crate::chat::ChatView;
use crate::dashboard::Dashboard;
use crate::setup::SetupBanner;
use crate::sidebar::Sidebar;
use crate::status_bar::StatusBar;
use crate::types::*;
use crate::util::{Dot, MiniLimits};
use leptos::ev;
use leptos::prelude::*;
use leptos::task::spawn_local;
use std::time::Duration;
use wasm_bindgen::JsCast;

#[derive(Debug, Clone, PartialEq)]
pub struct Toast {
    pub id: u32,
    pub text: String,
    pub error: bool,
}

/// Estado global da UI. É `Copy` (só sinais), então pode ir para qualquer closure.
#[derive(Clone, Copy)]
pub struct AppCtx {
    pub accounts: RwSignal<Vec<AccountView>>,
    pub config: RwSignal<Option<ConfigView>>,
    /// Árvore da sidebar (todas as contas).
    pub tree: RwSignal<Vec<AccountTree>>,
    pub tree_loading: RwSignal<bool>,
    pub tabs: RwSignal<Vec<Tab>>,
    pub active: RwSignal<Option<u32>>,
    next_id: StoredValue<u32>,
    pub toast: RwSignal<Option<Toast>>,
    /// Incrementa a cada `sessions-changed`; `last_change` traz o payload do último evento.
    pub sessions_tick: RwSignal<u64>,
    pub last_change: RwSignal<SessionsChanged>,
    /// "auto" | "light" | "dark".
    pub theme: RwSignal<String>,
    /// CSS do realce de código (vem do backend).
    pub syntax_css: RwSignal<String>,
}

impl AppCtx {
    fn new() -> Self {
        Self {
            accounts: RwSignal::new(vec![]),
            config: RwSignal::new(None),
            tree: RwSignal::new(vec![]),
            tree_loading: RwSignal::new(false),
            tabs: RwSignal::new(vec![]),
            active: RwSignal::new(None),
            next_id: StoredValue::new(1),
            toast: RwSignal::new(None),
            sessions_tick: RwSignal::new(0),
            last_change: RwSignal::new(SessionsChanged::default()),
            theme: RwSignal::new(load_theme()),
            syntax_css: RwSignal::new(String::new()),
        }
    }

    /// Contexto global (fornecido pelo [`App`]).
    pub fn get() -> Self {
        expect_context::<AppCtx>()
    }

    /// Conta pelo id (cópia).
    pub fn account(&self, id: &str) -> Option<AccountView> {
        self.accounts.with(|l| l.iter().find(|a| a.id == id).cloned())
    }

    /// Cor da conta (ou cinza).
    pub fn color_of(&self, id: &str) -> String {
        self.accounts.with(|l| l.iter().find(|a| a.id == id).map(|a| a.color.clone())).unwrap_or_else(|| "#94a3b8".into())
    }

    pub fn reload_accounts(self) {
        spawn_local(async move {
            match api::list_accounts().await {
                Ok(l) => self.accounts.set(l),
                Err(e) => self.error(format!("Contas: {e}")),
            }
            if let Ok(c) = api::get_config().await {
                self.config.set(Some(c));
            }
        });
    }

    pub fn reload_tree(self) {
        if self.tree_loading.get_untracked() {
            return;
        }
        self.tree_loading.set(true);
        spawn_local(async move {
            match api::list_projects(None).await {
                Ok(t) => self.tree.set(t),
                Err(e) => self.error(format!("Conversas: {e}")),
            }
            self.tree_loading.set(false);
        });
    }

    /// Abre (ou foca, se já aberta) uma aba. "Nova conversa" sempre abre uma aba nova.
    ///
    /// Conversas existentes são comparadas por conta + `session_id`/caminho do `.jsonl`
    /// ([`ChatTarget::same_session`]), **sem o título**: ele muda quando o CLI gera o dele, e
    /// antes isso fazia a mesma conversa abrir numa segunda aba. Quando a aba já existe, só o
    /// título dela é atualizado.
    pub fn open(self, kind: TabKind) -> u32 {
        let existing = self.tabs.with_untracked(|tabs| {
            tabs.iter()
                .find(|t| match (&t.kind, &kind) {
                    (TabKind::Usage, TabKind::Usage) | (TabKind::Accounts, TabKind::Accounts) => true,
                    (TabKind::Chat(a), TabKind::Chat(b)) => a.same_session(b),
                    (TabKind::Subagent(a), TabKind::Subagent(b)) => a.path.eq_ignore_ascii_case(&b.path),
                    _ => false,
                })
                .map(|t| t.id)
        });
        let id = match existing {
            Some(id) => {
                self.retitle(id, &kind);
                id
            }
            None => {
                let id = self.next_id.get_value();
                self.next_id.set_value(id + 1);
                self.tabs.update(|t| t.push(Tab { id, kind }));
                id
            }
        };
        self.active.set(Some(id));
        id
    }

    /// Atualiza o título da aba `id` com o de `kind`, se mudou (evita re-render à toa).
    fn retitle(self, id: u32, kind: &TabKind) {
        let TabKind::Chat(novo) = kind else { return };
        let Some(title) = novo.session.as_ref().map(|s| s.title.clone()) else { return };
        let stale = self.tabs.with_untracked(|tabs| {
            tabs.iter()
                .find(|t| t.id == id)
                .is_some_and(|t| matches!(&t.kind, TabKind::Chat(c) if c.session.as_ref().is_some_and(|s| s.title != title)))
        });
        if stale {
            self.tabs.update(|tabs| {
                if let Some(TabKind::Chat(c)) = tabs.iter_mut().find(|t| t.id == id).map(|t| &mut t.kind) {
                    if let Some(s) = c.session.as_mut() {
                        s.title = title;
                    }
                }
            });
        }
    }

    /// Troca o conteúdo de uma aba (ex.: o chat ganhou `session` depois da 1ª mensagem).
    /// A visão já montada continua viva; só o título/metadados da aba mudam.
    /// Ainda sem uso: reservado para o chat ao vivo (próxima fase).
    #[allow(dead_code)]
    pub fn update_tab(self, id: u32, kind: TabKind) {
        self.tabs.update(|tabs| {
            if let Some(t) = tabs.iter_mut().find(|t| t.id == id) {
                t.kind = kind;
            }
        });
    }

    pub fn close(self, id: u32) {
        let mut next = None;
        self.tabs.update(|tabs| {
            if let Some(i) = tabs.iter().position(|t| t.id == id) {
                tabs.remove(i);
                next = tabs.get(i).or_else(|| tabs.last()).map(|t| t.id);
            }
        });
        if self.active.get_untracked() == Some(id) {
            self.active.set(next);
        }
    }

    /// Conta da aba ativa (para a barra de status).
    pub fn active_account(&self) -> Option<String> {
        let id = self.active.get()?;
        self.tabs.with(|tabs| match &tabs.iter().find(|t| t.id == id)?.kind {
            TabKind::Chat(c) => Some(c.account.clone()),
            _ => None,
        })
    }

    fn show_toast(self, text: String, error: bool) {
        let id = self.toast.with_untracked(|t| t.as_ref().map_or(0, |t| t.id)) + 1;
        self.toast.set(Some(Toast { id, text, error }));
        set_timeout(
            move || {
                if self.toast.with_untracked(|t| t.as_ref().is_some_and(|t| t.id == id)) {
                    self.toast.set(None);
                }
            },
            Duration::from_secs(if error { 7 } else { 4 }),
        );
    }

    pub fn info(self, text: impl Into<String>) {
        self.show_toast(text.into(), false);
    }

    pub fn error(self, text: impl Into<String>) {
        self.show_toast(text.into(), true);
    }
}

const THEME_KEY: &str = "relay.theme";

fn load_theme() -> String {
    web_sys::window()
        .and_then(|w| w.local_storage().ok().flatten())
        .and_then(|s| s.get_item(THEME_KEY).ok().flatten())
        .filter(|t| t == "light" || t == "dark")
        .unwrap_or_else(|| "auto".into())
}

fn apply_theme(t: &str) {
    let Some(doc) = web_sys::window().and_then(|w| w.document()) else { return };
    if let Some(el) = doc.document_element() {
        let _ = if t == "auto" { el.remove_attribute("data-theme") } else { el.set_attribute("data-theme", t) };
    }
    if let Some(s) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
        let _ = s.set_item(THEME_KEY, t);
    }
}

/// Título e cor de uma aba.
fn tab_label(ctx: &AppCtx, kind: &TabKind) -> (String, Option<String>) {
    match kind {
        TabKind::Chat(c) => {
            let project = c.project.rsplit(['\\', '/']).next().unwrap_or(&c.project).to_string();
            let title = match &c.session {
                Some(s) => s.title.clone(),
                None => format!("Nova conversa · {project}"),
            };
            (title, Some(ctx.color_of(&c.account)))
        }
        TabKind::Usage => ("Consumo".into(), None),
        TabKind::Accounts => ("Contas".into(), None),
        TabKind::Subagent(s) => (s.label.clone(), None),
    }
}

#[component]
fn TabBar() -> impl IntoView {
    let ctx = AppCtx::get();
    view! {
        <div class="tabbar" role="tablist">
            <For each=move || ctx.tabs.get() key=|t| (t.id, format!("{:?}", t.kind)) let:tab>
                {
                    let id = tab.id;
                    let (title, color) = tab_label(&ctx, &tab.kind);
                    let icon = match tab.kind {
                        TabKind::Usage => "◔",
                        TabKind::Accounts => "⚙",
                        TabKind::Subagent(_) => "◈",
                        TabKind::Chat(_) => "",
                    };
                    view! {
                        <div
                            class="tab"
                            role="tab"
                            class:active=move || ctx.active.get() == Some(id)
                            title=title.clone()
                            on:click=move |_| ctx.active.set(Some(id))
                            on:auxclick=move |e: ev::MouseEvent| {
                                if e.button() == 1 {
                                    ctx.close(id)
                                }
                            }
                        >
                            {color.map(|c| view! { <Dot color=c /> })}
                            {(!icon.is_empty()).then(|| view! { <span class="tab-icon">{icon}</span> })}
                            <span class="tab-title">{title.clone()}</span>
                            <button
                                class="tab-close"
                                title="Fechar aba"
                                on:click=move |e| {
                                    e.stop_propagation();
                                    ctx.close(id);
                                }
                            >
                                "×"
                            </button>
                        </div>
                    }
                }
            </For>
        </div>
    }
}

/// Tela inicial (sem abas): cartões das contas com 5h/semanal.
#[component]
fn Welcome() -> impl IntoView {
    let ctx = AppCtx::get();
    view! {
        <div class="welcome">
            <h1>"Relay"</h1>
            <p class="muted">"Escolha uma conversa na barra lateral ou comece uma nova em um projeto."</p>
            <div class="welcome-cards">
                <For each=move || ctx.accounts.get() key=|a| format!("{:?}", a) let:a>
                    <div class="welcome-card" style=format!("--acc:{}", a.color)>
                        <div class="welcome-card-head">
                            <Dot color=a.color.clone() />
                            <strong>{a.name.clone()}</strong>
                            {a.is_default.then(|| view! { <span class="badge">"padrão"</span> })}
                        </div>
                        <div class="muted small">{a.identity_label()}</div>
                        <MiniLimits limits=a.limits.clone() />
                    </div>
                </For>
            </div>
            <div class="welcome-actions">
                <button class="btn" on:click=move |_| { ctx.open(TabKind::Accounts); }>"Gerenciar contas"</button>
                <button class="btn ghost" on:click=move |_| { ctx.open(TabKind::Usage); }>"Ver consumo"</button>
            </div>
        </div>
    }
}

fn tab_view(id: u32, kind: TabKind) -> AnyView {
    match kind {
        TabKind::Chat(c) => view! { <ChatView tab=id account=c.account project=c.project session=c.session /> }.into_any(),
        TabKind::Usage => view! { <Dashboard /> }.into_any(),
        TabKind::Accounts => view! { <AccountsPage /> }.into_any(),
        TabKind::Subagent(s) => view! { <SubagentView path=s.path label=s.label /> }.into_any(),
    }
}

#[component]
pub fn App() -> impl IntoView {
    let ctx = AppCtx::new();
    provide_context(ctx);
    // Métricas (limites ao vivo, eventos de consumo): usado pelo painel e pela barra de status.
    crate::dashboard::api::Hub::install(ctx);

    Effect::new(move |_| apply_theme(&ctx.theme.get()));

    // Carga inicial.
    ctx.reload_accounts();
    ctx.reload_tree();
    spawn_local(async move {
        if let Ok(css) = api::syntax_css().await {
            ctx.syntax_css.set(css);
        }
    });
    if !api::is_tauri() {
        ctx.error("Abra pelo app (cargo tauri dev): fora do Tauri os comandos não funcionam.");
    }

    // Eventos do backend.
    api::listen::<SessionsChanged>(api::events::SESSIONS_CHANGED, move |p| {
        ctx.last_change.set(p);
        ctx.sessions_tick.update(|t| *t += 1);
        ctx.reload_tree();
    });
    api::listen::<serde_json::Value>(api::events::CONFIG_CHANGED, move |_| {
        ctx.reload_accounts();
        ctx.reload_tree();
    });
    api::listen::<LoginFinished>(api::events::LOGIN_FINISHED, move |p| {
        if p.ok {
            ctx.info(format!("Login da conta '{}' concluído.", p.id));
        } else {
            ctx.error(format!("Login da conta '{}' falhou: {}", p.id, p.error.unwrap_or_default()));
        }
        ctx.reload_accounts();
    });

    // Limites mudam com o uso (o CLI regrava o cache): relê as contas a cada minuto.
    let _ = set_interval_with_handle(move || ctx.reload_accounts(), Duration::from_secs(60));

    // Links externos (markdown) abrem no navegador padrão.
    let _ = window_event_listener(ev::click, move |e: ev::MouseEvent| {
        let Some(el) = e.target().and_then(|t| t.dyn_into::<web_sys::Element>().ok()) else { return };
        let Ok(Some(a)) = el.closest("a[href]") else { return };
        let href = a.get_attribute("href").unwrap_or_default();
        if href.starts_with("http://") || href.starts_with("https://") || href.starts_with("mailto:") {
            e.prevent_default();
            spawn_local(async move {
                if let Err(err) = api::open_url(&href).await {
                    ctx.error(err);
                }
            });
        } else if href == "#" {
            e.prevent_default();
        }
    });

    view! {
        <style>{move || ctx.syntax_css.get()}</style>
        <div class="layout">
            <Sidebar />
            <main class="main">
                // Faixa de primeira execução (sem `claude.exe` / sem conta conectada).
                <SetupBanner />
                <TabBar />
                <div class="tab-views">
                    <Show when=move || ctx.tabs.with(|t| t.is_empty())>
                        <Welcome />
                    </Show>
                    <For each=move || ctx.tabs.get() key=|t| t.id let:tab>
                        {
                            let id = tab.id;
                            view! {
                                <div class="tab-view" class:hidden=move || ctx.active.get() != Some(id)>
                                    {tab_view(id, tab.kind.clone())}
                                </div>
                            }
                        }
                    </For>
                </div>
            </main>
            <StatusBar />
        </div>
        {move || {
            ctx.toast
                .get()
                .map(|t| {
                    view! {
                        <div class="toast" class:error=t.error on:click=move |_| ctx.toast.set(None)>
                            {t.text}
                        </div>
                    }
                })
        }}
    }
}
