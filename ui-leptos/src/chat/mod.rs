//! Chat ao vivo de uma aba: um processo `claude.exe` por aba (no backend, `commands/chat.rs`).
//!
//! - Props: `tab` (id da aba no `AppCtx`), `account`, `project` (pasta/cwd) e `session`
//!   (`None` = nova conversa).
//! - A aba continua montada quando inativa (só fica oculta), então o processo e o streaming
//!   seguem em segundo plano. Fechar a aba encerra o processo (`chat_close`).
//! - Conversa existente: o histórico vem de `chat_history` (com diffs) e o processo só sobe no
//!   primeiro envio, com `--resume <id>`. Conversa nova: quando ganha id e `.jsonl`, a aba
//!   passa a apontar para ela (`AppCtx::update_tab`), e o título muda.
//!
//! Submódulos: [`transcript`] (itens), [`permission`] (permissão, plano, perguntas),
//! [`composer`] (entrada), [`api`] (comandos e roteamento de eventos), [`types`].

pub mod api;
pub mod composer;
pub mod permission;
pub mod subagent;
pub mod transcript;
pub mod types;

use crate::app::AppCtx;
use crate::types::{ChatTarget, Item, SessionRef, TabKind};
use crate::util::Dot;
use composer::{mode_label, Composer};
use leptos::prelude::*;
use leptos::task::spawn_local;
use permission::PermissionPanel;
use transcript::TranscriptList;
use types::*;

/// Linhas de stderr guardadas para o aviso de erro.
const STDERR_KEEP: usize = 60;

/// Escapa texto para HTML (para avisos montados na UI).
pub fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn now_iso() -> String {
    String::from(js_sys::Date::new_0().to_iso_string())
}

/// Estado de uma aba de chat. É `Copy` (só sinais), então vai para qualquer closure.
#[derive(Clone, Copy)]
pub struct Chat {
    pub ctx: AppCtx,
    pub tab: u32,
    /// Id da aba no backend (único por montagem).
    pub tab_key: StoredValue<String>,
    pub account: StoredValue<String>,
    pub project: StoredValue<String>,
    pub entries: RwSignal<Vec<Entry>>,
    pub live: RwSignal<Option<LiveBlock>>,
    pub thinking_tokens: RwSignal<u64>,
    pub perms: RwSignal<Vec<PermissionView>>,
    pub busy: RwSignal<bool>,
    pub status: RwSignal<Option<String>>,
    /// Há processo rodando para a aba.
    pub started: RwSignal<bool>,
    pub starting: RwSignal<bool>,
    pub session_id: RwSignal<Option<String>>,
    pub session_path: RwSignal<Option<String>>,
    /// Sub-agentes (`Task`) desta conversa, para ligar os cards às transcrições deles.
    pub subagents: RwSignal<Vec<crate::types::SubagentInfo>>,
    pub title: RwSignal<String>,
    /// Modelo pedido (`""` = padrão da conta).
    pub model: RwSignal<String>,
    /// Modelo real informado pelo CLI (`system/init`).
    pub actual_model: RwSignal<Option<String>>,
    pub mode: RwSignal<String>,
    pub effort: RwSignal<String>,
    pub exited: RwSignal<Option<ExitInfo>>,
    pub last_result: RwSignal<Option<ResultView>>,
    pub queue: RwSignal<Vec<Outgoing>>,
    pub commands: RwSignal<Vec<CommandView>>,
    pub models: RwSignal<Vec<ModelView>>,
    caps_loading: RwSignal<bool>,
    pub bypass_allowed: RwSignal<bool>,
    pub stderr: RwSignal<Vec<String>>,
    pub rate: RwSignal<Option<RateInfo>>,
    pub load_error: RwSignal<Option<String>>,
    /// Versão do Claude Code (do `system/init`).
    pub version: RwSignal<Option<String>>,
    next_local: StoredValue<u32>,
}

impl Chat {
    fn new(ctx: AppCtx, tab: u32, account: String, project: String) -> Self {
        Self {
            ctx,
            tab,
            tab_key: StoredValue::new(format!("t{tab}-{}", js_sys::Date::now() as u64)),
            account: StoredValue::new(account),
            project: StoredValue::new(project),
            entries: RwSignal::new(vec![]),
            live: RwSignal::new(None),
            thinking_tokens: RwSignal::new(0),
            perms: RwSignal::new(vec![]),
            busy: RwSignal::new(false),
            status: RwSignal::new(None),
            started: RwSignal::new(false),
            starting: RwSignal::new(false),
            session_id: RwSignal::new(None),
            session_path: RwSignal::new(None),
            subagents: RwSignal::new(vec![]),
            title: RwSignal::new("Nova conversa".into()),
            model: RwSignal::new(String::new()),
            actual_model: RwSignal::new(None),
            mode: RwSignal::new("default".into()),
            effort: RwSignal::new(String::new()),
            exited: RwSignal::new(None),
            last_result: RwSignal::new(None),
            queue: RwSignal::new(vec![]),
            commands: RwSignal::new(vec![]),
            models: RwSignal::new(vec![]),
            caps_loading: RwSignal::new(false),
            bypass_allowed: RwSignal::new(false),
            stderr: RwSignal::new(vec![]),
            rate: RwSignal::new(None),
            load_error: RwSignal::new(None),
            version: RwSignal::new(None),
            next_local: StoredValue::new(1),
        }
    }

    fn next_id(&self) -> u32 {
        let n = self.next_local.get_value();
        self.next_local.set_value(n + 1);
        n
    }

    /// A aba está visível (é a ativa)?
    pub fn visible_untracked(&self) -> bool {
        self.ctx.active.get_untracked() == Some(self.tab)
    }

    /// Ferramenta rodando agora (último card sem resultado), para o indicador.
    pub fn running_tool(&self) -> Option<String> {
        self.entries.with(|v| match v.last().map(|e| &e.item) {
            Some(Item::Tool { name, result: None, .. }) => Some(name.clone()),
            _ => None,
        })
    }

    /// Insere ou substitui o item de chave `key`.
    fn upsert(&self, key: String, item: Item) {
        self.entries.update(|v| match v.iter_mut().rev().find(|e| e.key == key) {
            Some(e) => e.item = item,
            None => v.push(Entry { key, item }),
        });
    }

    fn notice(&self, level: &str, text: &str) {
        let key = format!("notice-{}", self.next_id());
        self.upsert(key, Item::System { ts: Some(now_iso()), level: level.into(), html: esc(text) });
    }

    /// Carrega comandos, modelos e a permissão de bypass (uma vez; pode sondar o CLI sem gastar tokens).
    pub fn load_caps(&self) {
        let me = *self;
        if me.caps_loading.get_untracked() || (!me.commands.with_untracked(Vec::is_empty) && !me.models.with_untracked(Vec::is_empty)) {
            return;
        }
        me.caps_loading.set(true);
        spawn_local(async move {
            let (tab, acc, cwd) = (me.tab_key.get_value(), me.account.get_value(), me.project.get_value());
            match api::commands(&tab, &acc, &cwd).await {
                Ok(c) => {
                    let _ = me.commands.try_set(c);
                }
                Err(e) => me.ctx.error(format!("Comandos: {e}")),
            }
            if let Ok(m) = api::models(&tab, &acc, &cwd).await {
                let _ = me.models.try_set(m);
            }
            let _ = me.caps_loading.try_set(false);
        });
    }

    /// Garante o processo do Claude (no primeiro envio ou ao reiniciar).
    async fn ensure_started(&self) -> Result<(), String> {
        if self.started.get_untracked() {
            return Ok(());
        }
        self.starting.set(true);
        let opt = |s: String| (!s.is_empty()).then_some(s);
        let (model, mode, effort) = (opt(self.model.get_untracked()), opt(self.mode.get_untracked()), opt(self.effort.get_untracked()));
        let sid = self.session_id.get_untracked();
        let title = self.title.get_untracked();
        let r = api::start(
            &self.tab_key.get_value(),
            &self.account.get_value(),
            &self.project.get_value(),
            sid.as_deref(),
            model.as_deref(),
            mode.as_deref(),
            effort.as_deref(),
            Some(&title).filter(|t| *t != "Nova conversa").map(String::as_str),
        )
        .await;
        let _ = self.starting.try_set(false);
        let info = r?;
        self.started.set(true);
        self.exited.set(None);
        self.stderr.set(vec![]);
        self.bypass_allowed.set(info.bypass_allowed);
        if let Some(m) = info.permission_mode {
            self.mode.set(m);
        }
        if info.session_id.is_some() {
            self.session_id.set(info.session_id);
        }
        if let Some(m) = info.model {
            self.actual_model.set(Some(m));
        }
        // Com o processo vivo, os menus vêm da sessão (sem sondagem).
        self.commands.set(vec![]);
        self.load_caps();
        Ok(())
    }

    /// Envia (ou põe na fila, se houver turno em andamento).
    pub fn submit(&self, text: String, images: Vec<ImageAtt>) {
        let me = *self;
        if me.busy.get_untracked() || me.starting.get_untracked() {
            let id = me.next_id();
            me.queue.update(|q| q.push(Outgoing { id, text, images }));
            return;
        }
        spawn_local(async move { me.send_now(text, images).await });
    }

    async fn send_now(&self, text: String, images: Vec<ImageAtt>) {
        let me = *self;
        // Mostra a mensagem na hora (o HTML final vem do backend).
        let key = format!("local-{}", me.next_id());
        let placeholder = Item::User {
            uuid: String::new(),
            ts: Some(now_iso()),
            html: format!("<p style=\"white-space:pre-wrap\">{}</p>", esc(text.trim())),
            images: images.len() as u32,
        };
        me.upsert(key.clone(), placeholder);
        me.busy.set(true);
        if me.title.get_untracked() == "Nova conversa" && !text.trim().is_empty() {
            me.title.set(text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(80).collect());
        }
        if let Err(e) = me.ensure_started().await {
            me.busy.set(false);
            me.entries.update(|v| v.retain(|x| x.key != key));
            me.ctx.error(format!("Não foi possível iniciar o Claude: {e}"));
            me.notice("error", &format!("Não foi possível iniciar o Claude: {e}"));
            return;
        }
        match api::send(&me.tab_key.get_value(), &text, &images).await {
            Ok(item) => me.upsert(key, item),
            Err(e) => {
                me.busy.set(false);
                me.entries.update(|v| v.retain(|x| x.key != key));
                me.ctx.error(format!("Envio: {e}"));
            }
        }
    }

    /// Esc / botão Parar.
    pub fn interrupt(&self) {
        let me = *self;
        if !me.started.get_untracked() {
            return;
        }
        spawn_local(async move {
            if let Err(e) = api::interrupt(&me.tab_key.get_value()).await {
                me.ctx.error(format!("Interromper: {e}"));
            }
        });
    }

    pub fn change_mode(&self, m: String) {
        let me = *self;
        if m == "bypassPermissions" {
            let ok = web_sys::window()
                .and_then(|w| w.confirm_with_message("Modo bypass: o Claude roda qualquer ferramenta sem pedir permissão. Continuar?").ok())
                .unwrap_or(false);
            if !ok {
                // Devolve o seletor ao modo atual.
                let cur = me.mode.get_untracked();
                me.mode.set(String::new());
                me.mode.set(cur);
                return;
            }
        }
        let prev = me.mode.get_untracked();
        me.mode.set(m.clone());
        if me.started.get_untracked() {
            spawn_local(async move {
                if let Err(e) = api::set_mode(&me.tab_key.get_value(), &m).await {
                    me.ctx.error(format!("Modo: {e}"));
                    let _ = me.mode.try_set(prev);
                }
            });
        }
    }

    pub fn change_model(&self, v: String) {
        let me = *self;
        me.model.set(v.clone());
        if me.started.get_untracked() {
            spawn_local(async move {
                let m = (!v.is_empty()).then_some(v);
                match api::set_model(&me.tab_key.get_value(), m.as_deref()).await {
                    Ok(()) => me.ctx.info(format!("Modelo: {}", m.as_deref().unwrap_or("padrão da conta"))),
                    Err(e) => me.ctx.error(format!("Modelo: {e}")),
                }
            });
        }
    }

    pub fn change_effort(&self, v: String) {
        let me = *self;
        me.effort.set(v.clone());
        if me.started.get_untracked() {
            spawn_local(async move {
                let e = (!v.is_empty()).then_some(v);
                if let Err(err) = api::set_effort(&me.tab_key.get_value(), e.as_deref()).await {
                    me.ctx.error(format!("Esforço: {err}"));
                }
            });
        }
    }

    /// Reinicia o processo (depois de um erro), retomando a conversa.
    pub fn restart(&self) {
        let me = *self;
        me.started.set(false);
        spawn_local(async move {
            match me.ensure_started().await {
                Ok(()) => me.ctx.info("Processo do Claude reiniciado."),
                Err(e) => me.ctx.error(format!("Reiniciar: {e}")),
            }
        });
    }

    /// Manda a próxima mensagem da fila (depois do fim do turno).
    fn dequeue(&self) {
        let next = self.queue.try_update(|q| (!q.is_empty()).then(|| q.remove(0))).flatten();
        if let Some(m) = next {
            self.submit(m.text, m.images);
        }
    }

    /// Acrescenta um delta ao bloco em streaming (cria um bloco novo se mudou o índice ou o tipo).
    fn push_delta(&self, index: u64, text: String, thinking: bool) {
        self.live.update(|l| {
            if l.as_ref().is_none_or(|b| b.index != index || b.thinking != thinking) {
                *l = Some(LiveBlock { index, thinking, ..Default::default() });
            }
            if let Some(b) = l.as_mut() {
                b.raw.push_str(&text);
            }
        });
    }

    fn on_event(&self, ev: ChatEvent) {
        match ev {
            ChatEvent::Init { session_id, model, permission_mode, version, .. } => {
                if !version.is_empty() {
                    self.version.set(Some(version));
                }
                if !session_id.is_empty() {
                    self.session_id.set(Some(session_id));
                }
                self.actual_model.set(Some(model));
                if !permission_mode.is_empty() {
                    self.mode.set(permission_mode);
                }
            }
            ChatEvent::Session { session_id, path, title } => {
                self.session_id.set(Some(session_id.clone()));
                if let Some(t) = title.filter(|t| !t.is_empty()) {
                    self.title.set(t);
                }
                if let Some(p) = path {
                    self.session_path.set(Some(p.clone()));
                    let target = ChatTarget {
                        account: self.account.get_value(),
                        project: self.project.get_value(),
                        session: Some(SessionRef { id: session_id, path: p, title: self.title.get_untracked() }),
                    };
                    self.ctx.update_tab(self.tab, TabKind::Chat(target));
                }
            }
            ChatEvent::Status { status, permission_mode } => {
                self.status.set(status);
                if let Some(m) = permission_mode {
                    self.mode.set(m);
                }
            }
            ChatEvent::BlockStart { index, block, tool_id, tool_name } => match block.as_str() {
                "text" | "thinking" => {
                    self.live.set(Some(LiveBlock { index, thinking: block == "thinking", ..Default::default() }));
                }
                "tool_use" | "server_tool_use" => {
                    self.live.set(None);
                    if let Some(id) = tool_id {
                        let exists = self.entries.with_untracked(|v| v.iter().any(|e| e.key == id));
                        if !exists {
                            let item = Item::Tool {
                                id: id.clone(),
                                ts: Some(now_iso()),
                                name: tool_name.unwrap_or_else(|| "?".into()),
                                summary: String::new(),
                                input_html: String::new(),
                                result: None,
                            };
                            self.upsert(id, item);
                        }
                    }
                }
                _ => {}
            },
            ChatEvent::TextDelta { index, text } => self.push_delta(index, text, false),
            ChatEvent::ThinkingDelta { index, text } => self.push_delta(index, text, true),
            ChatEvent::StreamHtml { index, thinking, len, html } => {
                self.live.update(|l| {
                    let b = l.get_or_insert_with(|| LiveBlock { index, thinking, ..Default::default() });
                    b.thinking = thinking;
                    b.html = Some((len, html));
                });
            }
            ChatEvent::ThinkingTokens { estimated } => self.thinking_tokens.set(estimated),
            ChatEvent::BlockStop { .. } => self.live.set(None),
            ChatEvent::Item { key, item } => {
                if matches!(item, Item::Assistant { .. } | Item::Thinking { .. }) {
                    self.live.set(None);
                    self.thinking_tokens.set(0);
                }
                self.upsert(key, item);
            }
            ChatEvent::Permission(p) => {
                self.perms.update(|v| {
                    if !v.iter().any(|x| x.request_id == p.request_id) {
                        v.push(p);
                    }
                });
            }
            ChatEvent::PermissionCancelled { request_id } => self.perms.update(|v| v.retain(|x| x.request_id != request_id)),
            ChatEvent::Result(r) => {
                self.busy.set(false);
                self.status.set(None);
                self.live.set(None);
                self.thinking_tokens.set(0);
                self.last_result.set(Some(r));
                self.dequeue();
            }
            ChatEvent::RateLimit { status, limit_type, resets_at, utilization } => {
                self.rate.set((status != "allowed").then_some(RateInfo { status, limit_type, resets_at, utilization }));
            }
            ChatEvent::Notice { level, text } => self.notice(&level, &text),
            ChatEvent::Stderr { line } => self.stderr.update(|v| {
                v.push(line);
                let n = v.len().saturating_sub(STDERR_KEEP);
                v.drain(..n);
            }),
            ChatEvent::Exited { code, stderr } => {
                self.started.set(false);
                self.busy.set(false);
                self.status.set(None);
                self.live.set(None);
                self.perms.set(vec![]);
                let stderr = if stderr.is_empty() { self.stderr.get_untracked() } else { stderr };
                self.exited.set(Some(ExitInfo { code, stderr }));
            }
        }
    }
}

/// "1,2 mil" / "34 mil" / "1,5 mi".
fn fmt_tokens(n: u64) -> String {
    match n {
        0..=999 => n.to_string(),
        1_000..=999_999 => format!("{:.1} mil", n as f64 / 1000.0).replace(".0 ", " ").replace('.', ","),
        _ => format!("{:.1} mi", n as f64 / 1_000_000.0).replace('.', ","),
    }
}

#[component]
pub fn ChatView(tab: u32, account: String, project: String, session: Option<SessionRef>) -> impl IntoView {
    let ctx = AppCtx::get();
    let chat = Chat::new(ctx, tab, account.clone(), project.clone());
    let key = chat.tab_key.get_value();
    let body_ref = NodeRef::<leptos::html::Div>::new();
    let root_ref = NodeRef::<leptos::html::Div>::new();
    let stick = RwSignal::new(true);
    let loading = RwSignal::new(false);

    if let Some(s) = &session {
        chat.session_id.set(Some(s.id.clone()));
        chat.session_path.set(Some(s.path.clone()));
        chat.title.set(s.title.clone());
    }

    let scroll_bottom = move || {
        request_animation_frame(move || {
            if let Some(el) = body_ref.get_untracked() {
                el.set_scroll_top(el.scroll_height());
            }
        })
    };

    // Histórico da conversa (somente enquanto não há processo: depois, os itens chegam ao vivo).
    let load = move || {
        let Some(p) = chat.session_path.get_untracked() else { return };
        if chat.started.get_untracked() || chat.busy.get_untracked() {
            return;
        }
        loading.set(true);
        spawn_local(async move {
            // Sub-agentes antes do histórico: só os metadados (as transcrições podem ter MBs).
            // A ordem importa — os cards `Task` consultam a lista ao montar, para já abrir o card
            // que tem transcrição de sub-agente.
            if let Ok(list) = crate::api::list_subagents(&p).await {
                let _ = chat.subagents.try_set(list);
            }
            // `chat_history` traz os diffs; se falhar, a transcrição simples ainda serve.
            let res = match api::history(&p).await {
                Ok(t) => Ok(t),
                Err(e) => crate::api::load_transcript(&p).await.map_err(|_| e),
            };
            match res {
                Ok(t) => {
                    let entries: Vec<Entry> = t.items.into_iter().enumerate().map(|(i, item)| Entry { key: format!("h{i}"), item }).collect();
                    let _ = chat.entries.try_set(entries);
                    let _ = chat.load_error.try_set(None);
                    if stick.get_untracked() {
                        scroll_bottom();
                    }
                }
                Err(e) => {
                    let _ = chat.load_error.try_set(Some(e));
                }
            }
            let _ = loading.try_set(false);
        });
    };
    load();

    // Ao fim de cada turno, relê a lista de sub-agentes (o CLI pode ter criado outros).
    Effect::new(move |prev: Option<bool>| {
        let busy = chat.busy.get();
        if prev == Some(true) && !busy {
            if let Some(p) = chat.session_path.get_untracked() {
                spawn_local(async move {
                    if let Ok(list) = crate::api::list_subagents(&p).await {
                        let _ = chat.subagents.try_set(list);
                    }
                });
            }
        }
        busy
    });

    // A conversa mudou no disco (ex.: continuou no terminal) e não há processo nesta aba: recarrega.
    {
        let acc = account.clone();
        Effect::new(move |prev: Option<u64>| {
            let tick = ctx.sessions_tick.get();
            if prev.is_some_and(|p| p != tick) {
                let path = chat.session_path.get_untracked().unwrap_or_default();
                if !path.is_empty() && ctx.last_change.with_untracked(|c| c.touches(&acc, &path)) {
                    load();
                }
            }
            tick
        });
    }

    // Eventos do backend para esta aba.
    api::subscribe(&key, move |ev| chat.on_event(ev));
    {
        let key = key.clone();
        on_cleanup(move || {
            api::unsubscribe(&key);
            spawn_local(async move {
                let _ = api::close(&key).await;
            });
        });
    }
    {
        let acc = account.clone();
        spawn_local(async move {
            if let Ok(b) = api::bypass_allowed(&acc).await {
                let _ = chat.bypass_allowed.try_set(b);
            }
        });
    }

    // Auto-scroll: acompanha o fim enquanto o usuário não rolar para cima.
    Effect::new(move |_| {
        chat.entries.with(|v| (v.len(), v.last().map(|e| transcript::signature(&e.item))));
        chat.live.with(|l| l.as_ref().map(|b| b.raw.len()));
        chat.perms.with(Vec::len);
        chat.busy.get();
        if stick.get_untracked() {
            scroll_bottom();
        }
    });
    // Ao voltar para a aba: rola para o fim (se estava lá) e foca o composer.
    Effect::new(move |_| {
        if ctx.active.get() == Some(tab) {
            if stick.get_untracked() {
                scroll_bottom();
            }
            request_animation_frame(move || {
                if let Some(r) = root_ref.get_untracked() {
                    composer::focus_composer(&r);
                }
            });
        }
    });
    let on_scroll = move |_| {
        if let Some(el) = body_ref.get_untracked() {
            let near = el.scroll_height() - el.scroll_top() - el.client_height() < 60;
            if near != stick.get_untracked() {
                stick.set(near);
            }
        }
    };

    let color = ctx.color_of(&account);
    let acc_name = ctx.account(&account).map(|a| a.name).unwrap_or_else(|| account.clone());
    let project_name = project.rsplit(['\\', '/']).next().unwrap_or(&project).to_string();

    // HTML do bloco em streaming: markdown já renderizado + o resto ainda cru + cursor.
    let live_html = move || {
        chat.live.with(|l| {
            let Some(b) = l else { return String::new() };
            let (len, html) = b.html.clone().unwrap_or((0, String::new()));
            let tail = if len <= b.raw.len() && b.raw.is_char_boundary(len) { &b.raw[len..] } else { "" };
            let end = format!("<span class=\"raw-tail\">{}</span><span class=\"cursor\"></span>", esc(tail));
            // O cursor fica no fim do último parágrafo (e não numa linha própria depois dele).
            let trimmed = html.trim_end();
            match trimmed.strip_suffix("</p>") {
                Some(body) => format!("{body}{end}</p>"),
                None => format!("{html}{end}"),
            }
        })
    };

    view! {
        <div class="chat chat-live" style=format!("--acc:{color}") node_ref=root_ref>
            <header class="chat-head">
                <div class="chat-title">
                    <h2 title=move || chat.title.get()>{move || chat.title.get()}</h2>
                    <div class="muted small chat-sub">
                        <Dot color=color.clone() />
                        <span class="acc-label">{acc_name}</span>
                        <span class="sep">"·"</span>
                        <span class="path" title=project.clone()>{project_name}</span>
                        {move || {
                            chat.session_id
                                .get()
                                .map(|sid| {
                                    let short: String = sid.chars().take(8).collect();
                                    view! {
                                        <span class="sep">"·"</span>
                                        <code class="sid" title=format!("Sessão {sid}")>{short}</code>
                                    }
                                })
                        }}
                        <span class="sep">"·"</span>
                        <span class=move || format!("mode-badge mode-{}", chat.mode.get())>{move || mode_label(&chat.mode.get())}</span>
                        {move || chat.actual_model.get().map(|m| view! { <span class="model">{m}</span> })}
                    </div>
                </div>
                <div class="chat-head-right">
                    {move || {
                        chat.last_result
                            .get()
                            .map(|r| {
                                let tip = format!(
                                    "Último turno: {:.1}s, {} turno(s)\nEntrada {} · saída {} · cache lido {} · cache gravado {}\nCusto equivalente na API: US$ {:.4}",
                                    r.duration_ms as f64 / 1000.0,
                                    r.num_turns,
                                    r.input_tokens,
                                    r.output_tokens,
                                    r.cache_read_tokens,
                                    r.cache_write_tokens,
                                    r.cost_usd
                                );
                                let total = r.input_tokens + r.output_tokens + r.cache_read_tokens + r.cache_write_tokens;
                                view! { <span class="muted small turn-stats" title=tip>{format!("{} tokens · {:.1}s", fmt_tokens(total), r.duration_ms as f64 / 1000.0)}</span> }
                            })
                    }}
                    <span
                        class="proc"
                        class:on=move || chat.started.get()
                        title=move || {
                            if chat.started.get() {
                                format!("Processo do Claude ativo nesta aba (Claude Code {})", chat.version.get().unwrap_or_default())
                            } else {
                                "Sem processo (sobe no próximo envio)".to_string()
                            }
                        }
                    >
                        {move || if chat.starting.get() { "iniciando…" } else if chat.started.get() { "ativo" } else { "parado" }}
                    </span>
                    {move || {
                        (!chat.started.get() && chat.session_path.get().is_some())
                            .then(|| {
                                view! {
                                    <button class="btn ghost sm" title="Recarregar a transcrição do disco" on:click=move |_| load()>
                                        {move || if loading.get() { "Carregando…" } else { "Recarregar" }}
                                    </button>
                                }
                            })
                    }}
                </div>
            </header>
            {move || {
                chat.exited
                    .get()
                    .map(|x| {
                        let code = x.code.map(|c| format!(" (código {c})")).unwrap_or_default();
                        let has_err = !x.stderr.is_empty();
                        view! {
                            <div class="chat-banner warn">
                                <div class="row">
                                    <strong>{format!("O processo do Claude terminou{code}.")}</strong>
                                    <span class="muted small">"A conversa continua salva; reinicie para seguir."</span>
                                    <span class="grow"></span>
                                    <button class="btn sm" on:click=move |_| chat.restart()>"Reiniciar"</button>
                                    <button class="btn ghost sm" on:click=move |_| chat.exited.set(None)>"Dispensar"</button>
                                </div>
                                {has_err
                                    .then(|| {
                                        view! {
                                            <details class="stderr">
                                                <summary>"Saída de erro (stderr)"</summary>
                                                <pre class="plain">{x.stderr.join("\n")}</pre>
                                            </details>
                                        }
                                    })}
                            </div>
                        }
                    })
            }}
            {move || {
                chat.rate
                    .get()
                    .map(|r| {
                        let pct = r.utilization.map(|u| format!(" {:.0}%", u * 100.0)).unwrap_or_default();
                        let kind = match r.limit_type.as_deref() {
                            Some("five_hour") => "da janela de 5h",
                            Some("seven_day") => "semanal",
                            Some("seven_day_opus") => "semanal (Opus)",
                            Some("seven_day_sonnet") => "semanal (Sonnet)",
                            _ => "do plano",
                        };
                        let reset = r
                            .resets_at
                            .map(|t| {
                                let d = js_sys::Date::new(&((t as f64) * 1000.0).into());
                                format!(" · reinicia {:02}/{:02} {:02}:{:02}", d.get_date(), d.get_month() + 1, d.get_hours(), d.get_minutes())
                            })
                            .unwrap_or_default();
                        let blocked = r.status == "rejected";
                        view! {
                            <div class="chat-banner" class:warn=!blocked class:err=blocked>
                                {if blocked { format!("Limite {kind} atingido{pct}{reset}") } else { format!("Limite {kind} perto do fim:{pct} usado{reset}") }}
                                <button class="btn ghost xs" on:click=move |_| chat.rate.set(None)>"×"</button>
                            </div>
                        }
                    })
            }}
            <div class="chat-body" node_ref=body_ref on:scroll=on_scroll>
                {move || chat.load_error.get().map(|e| view! { <div class="alert error">{e}</div> })}
                {move || {
                    (chat.entries.with(Vec::is_empty) && !chat.busy.get() && chat.session_path.get().is_none())
                        .then(|| {
                            let p = chat.project.get_value();
                            view! {
                                <div class="empty">
                                    <p>"Nova conversa em " <code>{p}</code></p>
                                    <p class="muted small">
                                        "Digite / para comandos e skills, @ para mencionar arquivos, cole ou arraste imagens. "
                                        "Shift+Tab troca o modo de permissão."
                                    </p>
                                </div>
                            }
                        })
                }}
                <TranscriptList entries=chat.entries busy=chat.busy subagents=chat.subagents />
                <div class="transcript tail">
                    <Show when=move || chat.live.with(|l| l.as_ref().is_some_and(|b| b.thinking))>
                        <details class="thinking live" open=true>
                            <summary>"Pensando…"</summary>
                            <div class="prose" inner_html=live_html></div>
                        </details>
                    </Show>
                    <Show when=move || chat.live.with(|l| l.as_ref().is_some_and(|b| !b.thinking))>
                        <div class="msg assistant live">
                            <div class="prose streaming" inner_html=live_html></div>
                        </div>
                    </Show>
                    <PermissionPanel chat=chat />
                </div>
            </div>
            <Show when=move || !stick.get()>
                <button
                    class="jump"
                    on:click=move |_| {
                        stick.set(true);
                        scroll_bottom();
                    }
                >
                    "↓ Ir para o fim"
                </button>
            </Show>
            <Composer chat=chat />
        </div>
    }
}
