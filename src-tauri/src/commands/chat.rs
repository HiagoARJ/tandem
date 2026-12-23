//! Chat ao vivo (Fases 3 a 5): um processo `claude.exe` (via `tandem_core::engine`) por aba.
//!
//! ## Estado
//! [`Chats`] (gerenciado pelo Tauri) guarda as sessões vivas por `tab_id` (string criada pela UI,
//! única por aba): o [`EngineHandle`], a conta, a pasta e um pouco de estado (título, ocupado).
//! Cada sessão tem uma task ("pump") que lê os `EngineEvent` do motor e os traduz em
//! eventos para a UI.
//!
//! ## Eventos emitidos
//! - `chat-event` `{tab_id, event: ChatEvent}`, com `event` = `{"kind": "...", "data": ...}` (ver
//!   [`ChatEvent`]). Itens finalizados (mensagem do assistente, thinking, ferramenta + resultado,
//!   avisos) vão como [`Item`] já renderizado, no mesmo formato da transcrição (`load_transcript`).
//!   Deltas de texto e thinking vão crus (`text_delta`/`thinking_delta`), e de tempos em tempos o
//!   markdown parcial vai renderizado (`stream_html`), para o streaming já mostrar a formatação.
//! - `rate-limit` `{account, raw}`: cada `rate_limit_event` do CLI (usado pelo painel de consumo).
//! - `chat-attention` `{tab_id, account, kind: "done" | "permission", title, detail}`: fim de turno
//!   ou pedido de permissão/pergunta/plano (o painel de consumo transforma em notificação).
//!
//! ## Ciclo de vida
//! A UI chama `chat_start` no primeiro envio (com `resume` quando a conversa já existe) e depois
//! `chat_send`. `chat_close` encerra o processo da aba; ao fechar a janela, todos são encerrados.

mod agents;
pub(crate) mod diff;
mod files;

use crate::error::{fail, CmdResult};
use crate::render::{escape, markdown};
use crate::state::{self, blocking};
use crate::transcript::{self, Item, Transcript};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tandem_core::config::{Account, Config};
use tandem_core::engine::{
    self, EngineEvent, EngineHandle, ImageInput, InitializeResponse, PermissionDecision, PermissionMode, PermissionRequest, ResultInfo, SpawnOptions,
};
use tandem_core::paths;
use tauri::{AppHandle, Emitter, Manager, Runtime};

pub use agents::AgentsMap;
pub use files::FileHit;

/// Nomes dos eventos Tauri emitidos por este módulo.
pub mod events {
    /// Payload `{tab_id, event}` (ver [`super::ChatEvent`]).
    pub const CHAT_EVENT: &str = "chat-event";
    /// Payload `{account, raw}` (`raw` = `rate_limit_event` completo do CLI).
    pub const RATE_LIMIT: &str = "rate-limit";
    /// Payload `{tab_id, account, kind: "done"|"permission", title, detail}`.
    pub const CHAT_ATTENTION: &str = "chat-attention";
}

/// Intervalo mínimo entre renderizações do markdown parcial durante o streaming.
const STREAM_RENDER_EVERY: Duration = Duration::from_millis(110);
/// Prazo para o CLI sair sozinho depois de fechar o stdin (`chat_close`).
const CLOSE_GRACE: Duration = Duration::from_secs(3);
/// Linhas de stderr mandadas junto do aviso de saída do processo.
const EXIT_STDERR_LINES: usize = 20;

// ---------------------------------------------------------------------------
// Estado
// ---------------------------------------------------------------------------

/// Uma conversa com processo (vivo ou que já terminou, até a aba reiniciar ou fechar).
struct Live {
    tab_id: String,
    /// Rótulo da janela que abriu a conversa: fechar aquela janela encerra o processo (a aba
    /// some sem passar pelo `chat_close`).
    window: String,
    /// Conta DONA da pasta: é na pasta de configuração dela que o histórico é gravado.
    account: String,
    /// Conta cujo PLANO esta conversa consome. Igual a `account`, a não ser que o usuário
    /// tenha emprestado o plano de outra conta (ver [`borrowed_token`]).
    billing: String,
    /// Plano emprestado: identidade `(accountUuid, organizationUuid)` de quem paga, para o
    /// registro `borrowed_plans` (o CLI não grava na transcrição de quem era a credencial).
    lent: Option<(String, String)>,
    cwd: String,
    /// `--resume` usado ao iniciar (conversa existente). `None` = conversa nova.
    resumed: Option<String>,
    handle: EngineHandle,
    st: Mutex<LiveState>,
}

#[derive(Default)]
struct LiveState {
    /// Título da conversa (para notificações e para o título da aba nova).
    title: Option<String>,
    busy: bool,
    /// A UI já recebeu `session` com o caminho do `.jsonl` (só conversas novas).
    announced: bool,
    /// O trecho de plano emprestado desta sessão já foi aberto em `borrowed_plans`.
    borrow_open: bool,
}

/// Comandos/skills e modelos de uma conta (do `initialize` e do `system/init`).
#[derive(Debug, Clone, Default)]
struct Caps {
    commands: Vec<CommandView>,
    models: Vec<ModelView>,
}

/// Estado do módulo: sessões vivas, cache de capacidades por conta e sondagens em andamento.
#[derive(Default)]
pub struct Chats {
    live: Mutex<HashMap<String, Arc<Live>>>,
    caps: Mutex<HashMap<String, Caps>>,
    probing: Mutex<HashSet<String>>,
}

fn chats<R: Runtime>(app: &AppHandle<R>) -> tauri::State<'_, Chats> {
    app.state::<Chats>()
}

fn get_live<R: Runtime>(app: &AppHandle<R>, tab_id: &str) -> CmdResult<Arc<Live>> {
    state::lock(&chats(app).live).get(tab_id).cloned().ok_or_else(|| fail("esta aba não tem processo do Claude em execução"))
}

/// Sessão viva (que ainda aceita mensagens) da aba.
fn alive_live<R: Runtime>(app: &AppHandle<R>, tab_id: &str) -> CmdResult<Arc<Live>> {
    let l = get_live(app, tab_id)?;
    if !l.handle.is_alive() {
        return Err(fail("o processo do Claude desta aba terminou; reinicie a conversa"));
    }
    Ok(l)
}

/// A sessão ainda é a atual da aba? (Depois de um reinício, eventos do processo antigo são ignorados.)
fn is_current<R: Runtime>(app: &AppHandle<R>, live: &Arc<Live>) -> bool {
    state::lock(&chats(app).live).get(&live.tab_id).is_some_and(|l| Arc::ptr_eq(l, live))
}

// ---------------------------------------------------------------------------
// Tipos enviados à UI
// ---------------------------------------------------------------------------

/// Slash command ou skill para o menu `/` do composer.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct CommandView {
    pub name: String,
    pub description: String,
    pub argument_hint: String,
    /// `command` | `skill`.
    pub kind: String,
}

/// Modelo para o seletor (do `initialize`).
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ModelView {
    /// Valor para `--model`/`set_model` (`default`, `opus`, `haiku`...).
    pub value: String,
    pub display_name: String,
    pub description: String,
    pub resolved: Option<String>,
    pub effort_levels: Vec<String>,
}

/// Pedido de permissão pronto para o diálogo da UI.
#[derive(Debug, Clone, Serialize)]
pub struct PermissionView {
    pub request_id: String,
    pub tool_name: String,
    pub display_name: String,
    pub title: Option<String>,
    pub description: Option<String>,
    pub decision_reason: Option<String>,
    pub blocked_path: Option<String>,
    /// `tool` | `plan` (ExitPlanMode) | `question` (AskUserQuestion).
    pub kind: String,
    /// Resumo de uma linha (comando, caminho...).
    pub summary: String,
    /// Entrada renderizada (comando realçado, diff da edição...).
    pub input_html: String,
    /// ExitPlanMode: plano em HTML e o arquivo onde foi salvo.
    pub plan_html: Option<String>,
    pub plan_file: Option<String>,
    /// Texto descritivo de cada sugestão de "permitir sempre" (mesma ordem de `permission_suggestions`).
    pub suggestions: Vec<String>,
    /// O CLI permite oferecer "permitir sempre".
    pub can_always: bool,
    pub default_to_no: bool,
    /// Sub-agente que pediu (quando não é a conversa principal).
    pub agent_id: Option<String>,
    /// Entrada crua (AskUserQuestion: `questions[]` com `options`, `multiSelect`, `preview`...).
    pub input: Value,
}

/// Fim de turno, resumido.
#[derive(Debug, Clone, Serialize)]
pub struct ResultView {
    pub subtype: String,
    pub is_error: bool,
    /// Turno interrompido pelo usuário (Esc).
    pub interrupted: bool,
    pub duration_ms: u64,
    pub cost_usd: f64,
    pub num_turns: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub context_window: Option<u64>,
    pub errors: Vec<String>,
}

/// Evento de uma aba (`chat-event`). Em JSON: `{"kind":"text_delta","data":{...}}`.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", content = "data", rename_all = "snake_case")]
pub enum ChatEvent {
    /// `system/init` (a cada turno): sessão, modelo e modo vigentes.
    Init {
        session_id: String,
        model: String,
        permission_mode: String,
        cwd: String,
        version: String,
    },
    /// Conversa nova ganhou id e `.jsonl` (a UI atualiza o título da aba e a liga à sidebar).
    Session {
        session_id: String,
        path: Option<String>,
        title: Option<String>,
    },
    /// `system/status`: `status` (`requesting`, `compacting` ou `null`) e troca de modo.
    Status {
        status: Option<String>,
        permission_mode: Option<String>,
    },
    /// Começo de um bloco da resposta (`text`, `thinking`, `tool_use`).
    BlockStart {
        index: u64,
        block: String,
        tool_id: Option<String>,
        tool_name: Option<String>,
    },
    TextDelta {
        index: u64,
        text: String,
    },
    ThinkingDelta {
        index: u64,
        text: String,
    },
    /// Markdown parcial do bloco atual, renderizado a partir dos primeiros `len` bytes do texto.
    StreamHtml {
        index: u64,
        thinking: bool,
        len: usize,
        html: String,
    },
    /// Estimativa de tokens de raciocínio (quando o texto do thinking não é exibido).
    ThinkingTokens {
        estimated: u64,
    },
    BlockStop {
        index: u64,
    },
    /// Item finalizado. A UI substitui o item de mesma `key` (ex.: card da ferramenta ganha o resultado).
    Item {
        key: String,
        item: Item,
    },
    Permission(PermissionView),
    PermissionCancelled {
        request_id: String,
    },
    Result(ResultView),
    /// Resumo do `rate_limit_event` (o cru vai no evento global `rate-limit`).
    RateLimit {
        status: String,
        limit_type: Option<String>,
        resets_at: Option<i64>,
        utilization: Option<f64>,
    },
    /// Sinal de vida de um sub-agente (`Task`) em andamento.
    ///
    /// A transcrição completa do sub-agente é gravada no disco pelo CLI e já tem aba própria
    /// (`list_subagents` + a aba somente leitura). Isto aqui existe só para o cartão `Task` não
    /// ficar parado enquanto ele trabalha, então vai de propósito **sem os deltas**: um
    /// sub-agente escreve milhares de deltas por turno, e repassá-los seria inundar a UI com
    /// tráfego que ninguém lê. Só linha FINALIZADA (um texto, uma ferramenta, um resultado).
    Subagent {
        /// `tool_use_id` da chamada `Task` que criou o sub-agente.
        parent: String,
        /// `text` | `tool` | `tool_result`.
        kind: String,
        /// Nome da ferramenta, quando `kind == "tool"`.
        name: Option<String>,
        /// Resumo de uma linha.
        text: String,
        /// O resultado da ferramenta foi erro.
        is_error: bool,
    },
    /// Aviso curto (`level`: info | warning | error).
    Notice {
        level: String,
        text: String,
    },
    Stderr {
        line: String,
    },
    /// O processo terminou (sempre o último evento da sessão).
    Exited {
        code: Option<i32>,
        stderr: Vec<String>,
    },
}

#[derive(Serialize, Clone)]
struct Envelope<'a> {
    tab_id: &'a str,
    event: &'a ChatEvent,
}

fn emit<R: Runtime>(app: &AppHandle<R>, tab_id: &str, event: &ChatEvent) {
    let _ = app.emit(events::CHAT_EVENT, Envelope { tab_id, event });
}

fn attention<R: Runtime>(app: &AppHandle<R>, live: &Live, kind: &str, detail: Option<String>) {
    let title = state::lock(&live.st).title.clone().unwrap_or_else(|| "Conversa".into());
    let _ =
        app.emit(events::CHAT_ATTENTION, json!({ "tab_id": live.tab_id, "account": live.account, "kind": kind, "title": title, "detail": detail }));
}

// ---------------------------------------------------------------------------
// Conversões
// ---------------------------------------------------------------------------

fn s<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k).and_then(Value::as_str)
}

fn now_iso() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// Mensagem de sub-agente (Task): não entra na lista principal.
fn is_sidechain(v: &Value) -> bool {
    v.get("parent_tool_use_id").is_some_and(|p| !p.is_null())
}

fn caps_from(init: Option<&InitializeResponse>, info: Option<&engine::InitInfo>) -> Caps {
    let mut commands: Vec<CommandView> = vec![];
    let mut seen = HashSet::new();
    let skills: HashSet<&str> = info.map(|i| i.skills.iter().map(String::as_str).collect()).unwrap_or_default();
    if let Some(r) = init {
        for c in &r.commands {
            if seen.insert(c.name.clone()) {
                commands.push(CommandView {
                    name: c.name.clone(),
                    description: c.description.clone(),
                    argument_hint: c.argument_hint.clone(),
                    kind: if skills.contains(c.name.as_str()) { "skill" } else { "command" }.into(),
                });
            }
        }
    }
    if let Some(i) = info {
        for (name, kind) in i.slash_commands.iter().map(|n| (n, "command")).chain(i.skills.iter().map(|n| (n, "skill"))) {
            if seen.insert(name.clone()) {
                commands.push(CommandView { name: name.clone(), description: String::new(), argument_hint: String::new(), kind: kind.into() });
            }
        }
    }
    let models = init
        .map(|r| {
            r.models
                .iter()
                .map(|m| ModelView {
                    value: m.value.clone(),
                    display_name: if m.display_name.is_empty() { m.value.clone() } else { m.display_name.clone() },
                    description: m.description.clone(),
                    resolved: m.resolved_model.clone(),
                    effort_levels: m.supported_effort_levels.clone(),
                })
                .collect()
        })
        .unwrap_or_default();
    Caps { commands, models }
}

/// Atualiza o cache de capacidades da conta com o que a sessão já sabe.
fn store_caps<R: Runtime>(app: &AppHandle<R>, account: &str, handle: &EngineHandle) {
    let caps = caps_from(handle.initialize_response().as_ref(), handle.init_info().as_ref());
    if !caps.commands.is_empty() || !caps.models.is_empty() {
        state::lock(&chats(app).caps).insert(account.to_string(), caps);
    }
}

/// Destino de uma regra de permissão, por extenso.
fn destination_label(d: Option<&str>) -> &'static str {
    match d {
        Some("session") | None => "nesta sessão",
        Some("localSettings") => "neste projeto (só nesta máquina)",
        Some("projectSettings") => "neste projeto",
        Some("userSettings") => "em todos os projetos",
        Some(_) => "",
    }
}

/// Texto de uma sugestão de "permitir sempre" (`PermissionUpdate` do SDK).
fn suggestion_label(v: &Value) -> String {
    let dest = destination_label(s(v, "destination"));
    match s(v, "type") {
        Some("addRules") | Some("replaceRules") => {
            let rules: Vec<String> = v
                .get("rules")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|r| match (s(r, "toolName"), s(r, "ruleContent")) {
                    (Some(t), Some(c)) if !c.is_empty() => format!("{t}({c})"),
                    (Some(t), _) => t.to_string(),
                    _ => "?".into(),
                })
                .collect();
            let verb = if s(v, "behavior") == Some("deny") { "Sempre negar" } else { "Sempre permitir" };
            format!("{verb} {} {dest}", rules.join(", "))
        }
        Some("setMode") => match s(v, "mode") {
            Some("acceptEdits") => format!("Aceitar edições automaticamente {dest}"),
            Some("bypassPermissions") => format!("Pular todas as permissões {dest}"),
            Some(m) => format!("Mudar para o modo {m} {dest}"),
            None => "Mudar o modo".into(),
        },
        Some("addDirectories") => {
            let dirs: Vec<&str> = v.get("directories").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
            format!("Permitir acesso a {} {dest}", dirs.join(", "))
        }
        Some(t) => t.to_string(),
        None => "Permitir sempre".into(),
    }
}

/// Melhora o card de algumas ferramentas: diff (Edit/Write/MultiEdit), plano, perguntas, tarefas.
fn enhance_tool(item: &mut Item, input: &Value, tool_use_result: Option<&Value>) {
    let Item::Tool { name, input_html, .. } = item else { return };
    if let Some(d) = diff::tool_diff(name, input, tool_use_result) {
        *input_html = d;
        return;
    }
    match name.as_str() {
        "ExitPlanMode" => {
            if let Some(p) = s(input, "plan") {
                *input_html = format!("<div class=\"prose plan\">{}</div>", markdown(p));
            }
        }
        "AskUserQuestion" => {
            let qs = input.get("questions").and_then(Value::as_array).cloned().unwrap_or_default();
            let mut h = String::from("<ul class=\"q-list\">");
            for q in &qs {
                let opts: Vec<String> =
                    q.get("options").and_then(Value::as_array).into_iter().flatten().filter_map(|o| s(o, "label")).map(escape).collect();
                h.push_str(&format!(
                    "<li><strong>{}</strong> <span class=\"muted\">{}</span></li>",
                    escape(s(q, "question").unwrap_or("")),
                    opts.join(" · ")
                ));
            }
            h.push_str("</ul>");
            *input_html = h;
        }
        "TodoWrite" => {
            let todos = input.get("todos").and_then(Value::as_array).cloned().unwrap_or_default();
            let mut h = String::from("<ul class=\"todo-list\">");
            for t in &todos {
                let st = s(t, "status").unwrap_or("pending");
                // A marca é um `<span>` VAZIO: quem desenha é o CSS da interface
                // (`ui/src/chat/chat.css`), com o ícone do lucide em máscara. Antes vinham os
                // glifos `☑ ◐ ☐` daqui, e eles dependiam de a fonte do Windows ter aqueles
                // caracteres — num Windows sem a Segoe UI Symbol certa viravam quadradinhos.
                h.push_str(&format!(
                    "<li class=\"todo {}\"><span class=\"todo-mark\" aria-hidden=\"true\"></span><span>{}</span></li>",
                    escape(st),
                    escape(s(t, "content").unwrap_or(""))
                ));
            }
            h.push_str("</ul>");
            *input_html = h;
        }
        _ => {}
    }
}

fn permission_view(req: &PermissionRequest) -> PermissionView {
    let kind = if req.is_exit_plan_mode() {
        "plan"
    } else if req.is_ask_user_question() {
        "question"
    } else {
        "tool"
    };
    let mut input_html = transcript::tool_input_html(&req.tool_name, &req.input);
    if let Some(d) = diff::tool_diff(&req.tool_name, &req.input, None) {
        input_html = d;
    }
    PermissionView {
        request_id: req.request_id.clone(),
        tool_name: req.tool_name.clone(),
        display_name: req.display_name.clone().unwrap_or_else(|| req.tool_name.clone()),
        title: req.title.clone(),
        description: req.description.clone(),
        decision_reason: req.decision_reason.clone(),
        blocked_path: req.blocked_path.clone(),
        kind: kind.into(),
        summary: transcript::tool_summary(&req.tool_name, &req.input),
        input_html,
        plan_html: req.plan().map(markdown),
        plan_file: s(&req.input, "planFilePath").map(String::from),
        suggestions: req.permission_suggestions.iter().map(suggestion_label).collect(),
        can_always: req.suppress_always_allow_rule != Some(true),
        default_to_no: req.default_to_no == Some(true),
        agent_id: req.agent_id.clone(),
        input: req.input.clone(),
    }
}

fn result_view(r: &ResultInfo) -> ResultView {
    let interrupted = r.is_error && r.subtype == "error_during_execution";
    let context_window = r.model_usage.as_object().and_then(|m| m.values().filter_map(|v| v.get("contextWindow")?.as_u64()).max());
    ResultView {
        subtype: r.subtype.clone(),
        is_error: r.is_error,
        interrupted,
        duration_ms: r.duration_ms,
        cost_usd: r.total_cost_usd,
        num_turns: r.num_turns,
        input_tokens: r.usage.input_tokens,
        output_tokens: r.usage.output_tokens,
        cache_read_tokens: r.usage.cache_read_input_tokens,
        cache_write_tokens: r.usage.cache_creation_input_tokens,
        context_window,
        // Diagnósticos internos do CLI não interessam ao usuário.
        errors: r.errors.iter().filter(|e| !e.starts_with("[ede_diagnostic]")).cloned().collect(),
    }
}

/// Procura o `.jsonl` da sessão nas pastas de projeto da conta.
fn find_session_file(acc: &Account, cwd: &str, session_id: &str) -> Option<PathBuf> {
    let name = format!("{session_id}.jsonl");
    let dir = acc.projects_dir();
    let guess = dir.join(paths::encode_project_dir(cwd)).join(&name);
    if guess.is_file() {
        return Some(guess);
    }
    std::fs::read_dir(&dir).ok()?.flatten().map(|e| e.path().join(&name)).find(|p| p.is_file())
}

/// `bypassPermissions` liberado para a conta? (Desligado se `settings.json` tiver
/// `permissions.disableBypassPermissionsMode = "disable"`, como no CLI.)
fn bypass_allowed(acc: &Account) -> bool {
    let p = acc.dir().join("settings.json");
    let Ok(v) = tandem_core::accounts::read_json(&p) else { return true };
    v.pointer("/permissions/disableBypassPermissionsMode").and_then(Value::as_str) != Some("disable")
}

// ---------------------------------------------------------------------------
// Tradução de eventos (uma task por sessão)
// ---------------------------------------------------------------------------

/// Bloco de conteúdo em streaming.
struct Block {
    index: u64,
    thinking: bool,
    text: String,
    rendered_len: usize,
    last_render: Instant,
}

struct Pump<R: Runtime> {
    app: AppHandle<R>,
    live: Arc<Live>,
    /// `tool_use_id` -> linha `assistant` com o `tool_use` (para montar o card com o resultado).
    tools: HashMap<String, Value>,
    block: Option<Block>,
}

impl<R: Runtime> Pump<R> {
    fn emit(&self, ev: ChatEvent) {
        emit(&self.app, &self.live.tab_id, &ev);
    }

    fn item(&self, key: String, item: Item) {
        self.emit(ChatEvent::Item { key, item });
    }

    /// Renderiza o markdown parcial do bloco atual (se mudou desde a última vez).
    fn render_block(&mut self, force: bool) {
        let Some(b) = self.block.as_mut() else { return };
        if b.text.len() == b.rendered_len || (!force && b.last_render.elapsed() < STREAM_RENDER_EVERY) {
            return;
        }
        b.rendered_len = b.text.len();
        b.last_render = Instant::now();
        let ev = ChatEvent::StreamHtml { index: b.index, thinking: b.thinking, len: b.text.len(), html: markdown(&b.text) };
        self.emit(ev);
    }

    fn delta(&mut self, index: u64, text: String, thinking: bool) {
        if self.block.as_ref().is_none_or(|b| b.index != index || b.thinking != thinking) {
            self.block = Some(Block { index, thinking, text: String::new(), rendered_len: 0, last_render: Instant::now() });
        }
        if let Some(b) = self.block.as_mut() {
            b.text.push_str(&text);
        }
        self.emit(if thinking { ChatEvent::ThinkingDelta { index, text } } else { ChatEvent::TextDelta { index, text } });
        self.render_block(false);
    }

    fn stream(&mut self, event: &Value) {
        match s(event, "type") {
            Some("content_block_start") => {
                let index = event.get("index").and_then(Value::as_u64).unwrap_or(0);
                let cb = event.get("content_block").cloned().unwrap_or(Value::Null);
                let block = s(&cb, "type").unwrap_or("").to_string();
                self.block = None;
                let (tool_id, tool_name) = if block == "tool_use" || block == "server_tool_use" {
                    (s(&cb, "id").map(String::from), s(&cb, "name").map(String::from))
                } else {
                    (None, None)
                };
                self.emit(ChatEvent::BlockStart { index, block, tool_id, tool_name });
            }
            Some("content_block_stop") => {
                let index = event.get("index").and_then(Value::as_u64).unwrap_or(0);
                self.render_block(true);
                self.block = None;
                self.emit(ChatEvent::BlockStop { index });
            }
            _ => {}
        }
    }

    fn assistant(&mut self, v: Value) {
        // O item final (já renderizado) substitui o bloco em streaming na UI.
        self.block = None;
        let uuid = s(&v, "uuid").unwrap_or("").to_string();
        let mut line = v;
        if line.get("timestamp").is_none() {
            line["timestamp"] = Value::String(now_iso());
        }
        let blocks = line.pointer("/message/content").and_then(Value::as_array).cloned().unwrap_or_default();
        for b in blocks.iter().filter(|b| s(b, "type") == Some("tool_use")) {
            if let Some(id) = s(b, "id") {
                self.tools.insert(id.to_string(), line.clone());
            }
        }
        let t = transcript::build(std::slice::from_ref(&line));
        for (n, mut it) in t.items.into_iter().enumerate() {
            let key = match &it {
                Item::Tool { id, .. } => id.clone(),
                _ => format!("{uuid}:{n}"),
            };
            if let Item::Tool { id, .. } = &it {
                let input = blocks.iter().find(|b| s(b, "id") == Some(id.as_str())).and_then(|b| b.get("input")).cloned().unwrap_or(Value::Null);
                enhance_tool(&mut it, &input, None);
            }
            self.item(key, it);
        }
    }

    fn tool_result(&mut self, v: Value) {
        let blocks = v.pointer("/message/content").and_then(Value::as_array).cloned().unwrap_or_default();
        let single = blocks.iter().filter(|b| s(b, "type") == Some("tool_result")).count() == 1;
        let tur = v.get("tool_use_result").filter(|_| single);
        for b in blocks.iter().filter(|b| s(b, "type") == Some("tool_result")) {
            let Some(id) = s(b, "tool_use_id") else { continue };
            let Some(call) = self.tools.remove(id) else { continue };
            let input = call
                .pointer("/message/content")
                .and_then(Value::as_array)
                .and_then(|c| c.iter().find(|x| s(x, "id") == Some(id)))
                .and_then(|x| x.get("input"))
                .cloned()
                .unwrap_or(Value::Null);
            // Só este tool_use + este resultado, para o `build` ligar os dois.
            let mut call_only = call.clone();
            if let Some(c) = call_only.pointer_mut("/message/content").and_then(Value::as_array_mut) {
                c.retain(|x| s(x, "id") == Some(id));
            }
            let mut res_only = v.clone();
            if let Some(c) = res_only.pointer_mut("/message/content").and_then(Value::as_array_mut) {
                c.retain(|x| s(x, "tool_use_id") == Some(id));
            }
            let t = transcript::build(&[call_only, res_only]);
            for mut it in t.items.into_iter().filter(|i| matches!(i, Item::Tool { id: x, .. } if x == id)) {
                enhance_tool(&mut it, &input, tur);
                self.item(id.to_string(), it);
            }
        }
    }

    fn user(&mut self, v: Value) {
        let uuid = s(&v, "uuid").unwrap_or("").to_string();
        let mut line = v;
        if line.get("timestamp").is_none() {
            line["timestamp"] = Value::String(now_iso());
        }
        for (n, it) in transcript::build(std::slice::from_ref(&line)).items.into_iter().enumerate() {
            self.item(format!("{uuid}:{n}"), it);
        }
    }

    fn system(&mut self, subtype: &str, raw: &Value) {
        match subtype {
            "status" => {
                let status = s(raw, "status").map(String::from);
                let permission_mode = s(raw, "permissionMode").map(String::from);
                self.emit(ChatEvent::Status { status, permission_mode });
            }
            "thinking_tokens" => {
                let estimated = raw.get("estimated_tokens").and_then(Value::as_u64).unwrap_or(0);
                self.emit(ChatEvent::ThinkingTokens { estimated });
            }
            "compact_boundary" => {
                let key = format!("{}:0", s(raw, "uuid").unwrap_or("compact"));
                self.item(key, Item::System { ts: Some(now_iso()), level: "compact".into(), html: "Conversa compactada".into() });
            }
            "api_retry" => {
                let attempt = raw.get("attempt").and_then(Value::as_u64).unwrap_or(0);
                let text = match s(raw, "error") {
                    Some(e) => format!("Erro da API, tentando de novo ({attempt}): {e}"),
                    None => format!("Erro da API, tentando de novo ({attempt})"),
                };
                self.emit(ChatEvent::Notice { level: "warning".into(), text });
            }
            "init" => {}
            _ if subtype.starts_with("hook") || subtype.starts_with("task") => {}
            _ => {
                // Saídas de comandos locais e outros avisos com texto.
                if let Some(text) = s(raw, "content").or_else(|| s(raw, "message")).filter(|t| !t.trim().is_empty()) {
                    let key = format!("{}:0", s(raw, "uuid").unwrap_or(subtype));
                    let level = s(raw, "level").unwrap_or("info").to_string();
                    self.item(key, Item::System { ts: Some(now_iso()), level, html: crate::render::plain(text) });
                }
            }
        }
    }

    /// Uma linha do assistente vinda de um sub-agente: texto escrito ou ferramenta chamada.
    fn subagent_assistant(&self, v: &Value) {
        let Some(parent) = s(v, "parent_tool_use_id").map(String::from) else { return };
        for b in v.pointer("/message/content").and_then(Value::as_array).into_iter().flatten() {
            match s(b, "type") {
                Some("text") => {
                    let t = s(b, "text").unwrap_or("").trim();
                    if !t.is_empty() {
                        self.emit(ChatEvent::Subagent {
                            parent: parent.clone(),
                            kind: "text".into(),
                            name: None,
                            text: tandem_core::sessions::truncate(t, 160),
                            is_error: false,
                        });
                    }
                }
                Some("tool_use") | Some("server_tool_use") => {
                    let name = s(b, "name").unwrap_or("?").to_string();
                    let input = b.get("input").cloned().unwrap_or(Value::Null);
                    let resumo = transcript::tool_summary(&name, &input);
                    self.emit(ChatEvent::Subagent {
                        parent: parent.clone(),
                        kind: "tool".into(),
                        name: Some(name),
                        text: tandem_core::sessions::truncate(&resumo, 120),
                        is_error: false,
                    });
                }
                _ => {}
            }
        }
    }

    /// O resultado de uma ferramenta do sub-agente (só o suficiente para saber que andou).
    fn subagent_tool_result(&self, v: &Value) {
        let Some(parent) = s(v, "parent_tool_use_id").map(String::from) else { return };
        for b in v.pointer("/message/content").and_then(Value::as_array).into_iter().flatten() {
            if s(b, "type") != Some("tool_result") {
                continue;
            }
            let texto = match b.get("content") {
                Some(Value::String(t)) => t.clone(),
                Some(Value::Array(blocks)) => blocks.iter().filter_map(|x| s(x, "text")).collect::<Vec<_>>().join(" "),
                _ => String::new(),
            };
            self.emit(ChatEvent::Subagent {
                parent: parent.clone(),
                kind: "tool_result".into(),
                name: None,
                text: tandem_core::sessions::truncate(texto.trim(), 120),
                is_error: b.get("is_error").and_then(Value::as_bool).unwrap_or(false),
            });
        }
    }

    fn result(&mut self, r: ResultInfo) {
        self.block = None;
        self.tools.clear();
        state::lock(&self.live.st).busy = false;
        // Conversa nova: anuncia id + `.jsonl` (o CLI já gravou a transcrição neste ponto).
        if self.live.resumed.is_none() && !state::lock(&self.live.st).announced {
            if let Some(sid) = self.live.handle.session_id() {
                let cfg = state::config(&self.app);
                let path = cfg.account(&self.live.account).and_then(|a| find_session_file(a, &self.live.cwd, &sid));
                let title = state::lock(&self.live.st).title.clone();
                if path.is_some() {
                    state::lock(&self.live.st).announced = true;
                }
                self.emit(ChatEvent::Session { session_id: sid, path: path.map(|p| p.to_string_lossy().into_owned()), title });
            }
        }
        let view = result_view(&r);
        if view.is_error && !view.interrupted && !view.errors.is_empty() {
            self.emit(ChatEvent::Notice { level: "error".into(), text: view.errors.join("\n") });
        }
        self.emit(ChatEvent::Result(view));
        attention(&self.app, &self.live, "done", r.result.as_deref().map(|t| tandem_core::sessions::truncate(t, 140)));
    }

    fn handle(&mut self, ev: EngineEvent) {
        match ev {
            EngineEvent::Init(info) => {
                store_caps(&self.app, &self.live.account, &self.live.handle);
                borrow_ledger(&self.app, &self.live, &info.session_id, true);
                self.emit(ChatEvent::Init {
                    session_id: info.session_id,
                    model: info.model,
                    permission_mode: info.permission_mode,
                    cwd: info.cwd,
                    version: info.claude_code_version,
                });
            }
            EngineEvent::TextDelta { index, text, parent_tool_use_id: None } => self.delta(index, text, false),
            EngineEvent::ThinkingDelta { index, text, parent_tool_use_id: None } if !text.is_empty() => self.delta(index, text, true),
            EngineEvent::Stream { event, parent_tool_use_id: None } => self.stream(&event),
            EngineEvent::Assistant(v) if !is_sidechain(&v) => self.assistant(v),
            EngineEvent::ToolResult(v) if !is_sidechain(&v) => self.tool_result(v),
            EngineEvent::User(v) if !is_sidechain(&v) => self.user(v),
            // Sub-agente: o que sobrou do `is_sidechain` vira sinal de vida do cartão `Task`.
            EngineEvent::Assistant(v) => self.subagent_assistant(&v),
            EngineEvent::ToolResult(v) => self.subagent_tool_result(&v),
            EngineEvent::PermissionRequest(req) => {
                let view = permission_view(&req);
                // Bypass com "aprovar sozinho" ligado: responde na hora e não mostra o cartão.
                // Pergunta e plano (`kind` != "tool") precisam da pessoa e seguem o caminho normal.
                if auto_approves(&view.kind, self.live.handle.permission_mode().as_deref(), state::config(&self.app).bypass_auto_approve)
                    && self.live.handle.respond_permission(&req.request_id, PermissionDecision::allow()).is_ok()
                {
                    return;
                }
                let detail = match view.kind.as_str() {
                    "plan" => "Plano pronto para revisão".to_string(),
                    "question" => "O Claude tem uma pergunta".to_string(),
                    _ => format!("Permissão: {} {}", view.display_name, view.summary).trim().to_string(),
                };
                self.emit(ChatEvent::Permission(view));
                attention(&self.app, &self.live, "permission", Some(detail));
            }
            EngineEvent::PermissionCancelled { request_id } => self.emit(ChatEvent::PermissionCancelled { request_id }),
            EngineEvent::Result(r) => self.result(r),
            EngineEvent::RateLimit(v) => {
                let _ = self.app.emit(events::RATE_LIMIT, json!({ "account": self.live.billing, "raw": v }));
                let info = v.get("rate_limit_info").cloned().unwrap_or(Value::Null);
                self.emit(ChatEvent::RateLimit {
                    status: s(&info, "status").unwrap_or("").to_string(),
                    limit_type: s(&info, "rateLimitType").map(String::from),
                    resets_at: info.get("resetsAt").and_then(Value::as_i64),
                    utilization: info.get("utilization").and_then(Value::as_f64),
                });
            }
            EngineEvent::System { subtype, raw } => self.system(&subtype, &raw),
            EngineEvent::Stderr(line) | EngineEvent::NonJson(line) => self.emit(ChatEvent::Stderr { line }),
            EngineEvent::Exited(code) => {
                if let Some(sid) = self.live.handle.session_id() {
                    borrow_ledger(&self.app, &self.live, &sid, false);
                }
                state::lock(&self.live.st).busy = false;
                let tail = self.live.handle.stderr_tail();
                let stderr = tail[tail.len().saturating_sub(EXIT_STDERR_LINES)..].to_vec();
                self.emit(ChatEvent::Exited { code, stderr });
            }
            _ => {}
        }
    }
}

// ---------------------------------------------------------------------------
// Comandos
// ---------------------------------------------------------------------------

/// Resposta do `chat_start`.
#[derive(Debug, Clone, Serialize)]
pub struct StartInfo {
    pub session_id: Option<String>,
    pub model: Option<String>,
    pub permission_mode: Option<String>,
    pub pid: Option<u32>,
    pub bypass_allowed: bool,
    /// Conta cujo plano esta conversa consome (a dona da pasta, ou a emprestada).
    pub billing_account: String,
    /// Plano emprestado: quando o token de acesso emprestado expira (ms desde a época).
    pub billing_expires_ms: Option<i64>,
}

/// Inicia o processo do Claude para a aba (substitui um anterior da mesma aba).
///
/// A conta precisa ser a dona da pasta (`cfg.account_for(cwd)`), a não ser com `force_account`.
/// `resume`: id da conversa existente (`--resume`). `title`: título atual (para notificações).
#[tauri::command(rename_all = "snake_case")]
#[allow(clippy::too_many_arguments)]
pub async fn chat_start<R: Runtime>(
    app: AppHandle<R>,
    window: tauri::WebviewWindow<R>,
    tab_id: String,
    account: String,
    cwd: String,
    resume: Option<String>,
    model: Option<String>,
    permission_mode: Option<String>,
    effort: Option<String>,
    title: Option<String>,
    force_account: Option<bool>,
    billing_account: Option<String>,
) -> CmdResult<StartInfo> {
    let cfg: Config = state::config(&app);
    let acc = cfg.account(&account).cloned().ok_or_else(|| fail(format!("conta '{account}' não existe")))?;
    let owner = cfg.account_for(&cwd).id.clone();
    if owner != account && force_account != Some(true) {
        return Err(fail(format!(
            "a pasta {cwd} pertence à conta '{owner}', não a '{account}'. Abra a conversa pela conta certa ou mude a regra em Contas."
        )));
    }
    if !Path::new(&cwd).is_dir() {
        return Err(fail(format!("pasta do projeto não existe: {cwd}")));
    }
    let mode = match permission_mode.as_deref().filter(|m| !m.is_empty()) {
        Some(m) => PermissionMode::parse(m).ok_or_else(|| fail(format!("modo de permissão inválido: {m}")))?,
        None => PermissionMode::Default,
    };
    let allow_bypass = bypass_allowed(&acc);
    if mode == PermissionMode::BypassPermissions && !allow_bypass {
        return Err(fail("o modo bypass está desativado nas configurações desta conta"));
    }
    // Plano emprestado: a conversa continua NA MESMA pasta (mesmo histórico, mesma memória,
    // mesmo `--resume`), mas o processo sobe com a credencial de outra conta.
    let billing = billing_account.filter(|b| !b.is_empty() && *b != account);
    let mut env = vec![];
    let mut billing_expires_ms = None;
    let mut lent = None;
    if let Some(b) = &billing {
        let other = cfg.account(b).ok_or_else(|| fail(format!("conta '{b}' não existe")))?;
        let (token, expira) = borrowed_token(other)?;
        env.push(("CLAUDE_CODE_OAUTH_TOKEN".to_string(), token));
        billing_expires_ms = Some(expira);
        // Sem a identidade de quem paga, o painel de Consumo contaria esse uso para a dona da
        // pasta. Melhor recusar do que contar errado em silêncio.
        let id = tandem_core::accounts::read_json(&other.global_json()).ok().as_ref().and_then(tandem_core::accounts::identity_from_oauth);
        let (Some(acct), Some(org)) = (id.as_ref().and_then(|i| i.account_uuid.clone()), id.and_then(|i| i.organization_uuid)) else {
            return Err(fail(format!("não achei a identidade da conta '{}' (oauthAccount). Refaça o login dela em Contas.", other.name)));
        };
        lent = Some((acct, org));
    }
    let opts = SpawnOptions {
        cwd: PathBuf::from(&cwd),
        resume: resume.clone().filter(|r| !r.is_empty()),
        model: model.filter(|m| !m.is_empty() && m != "default").or_else(|| acc.default_model.clone()),
        permission_mode: mode,
        allow_bypass,
        effort: effort.filter(|e| !e.is_empty()),
        // Sem isso o texto do raciocínio chega vazio.
        thinking_display: Some("summarized".into()),
        // Raciocínio e descrições de ferramenta no idioma do usuário, não só a resposta.
        extra_args: cfg.language_prompt().map(|p| vec!["--append-system-prompt".into(), p]).unwrap_or_default(),
        env,
        ..Default::default()
    };

    // Processo anterior da aba (reinício): encerra em segundo plano.
    if let Some(old) = state::lock(&chats(&app).live).remove(&tab_id) {
        tauri::async_runtime::spawn(async move { old.handle.shutdown(CLOSE_GRACE).await });
    }

    let (handle, mut rx) = engine::spawn(&cfg, &acc, opts.clone()).await?;
    let live = Arc::new(Live {
        tab_id: tab_id.clone(),
        window: window.label().to_string(),
        account: account.clone(),
        billing: billing.clone().unwrap_or_else(|| account.clone()),
        lent,
        cwd: cwd.clone(),
        resumed: opts.resume.clone(),
        handle: handle.clone(),
        st: Mutex::new(LiveState { title, ..Default::default() }),
    });
    store_caps(&app, &account, &handle);
    // Conversa retomada: o id já é conhecido, então o registro de quem paga começa agora. Numa
    // conversa nova ele começa no `system/init`, que traz o id escolhido pelo CLI.
    if let Some(sid) = handle.session_id() {
        borrow_ledger(&app, &live, &sid, true);
    }
    // Outra chamada pode ter iniciado a mesma aba enquanto esperávamos o `initialize`.
    if let Some(prev) = state::lock(&chats(&app).live).insert(tab_id.clone(), live.clone()) {
        tauri::async_runtime::spawn(async move { prev.handle.shutdown(CLOSE_GRACE).await });
    }

    let mut pump = Pump { app: app.clone(), live: live.clone(), tools: HashMap::new(), block: None };
    tauri::async_runtime::spawn(async move {
        while let Some(ev) = rx.recv().await {
            if !is_current(&pump.app, &pump.live) {
                // A aba reiniciou ou fechou: os eventos deste processo não interessam mais.
                continue;
            }
            pump.handle(ev);
        }
    });

    Ok(StartInfo {
        session_id: handle.session_id(),
        model: handle.model(),
        permission_mode: handle.permission_mode(),
        pid: handle.pid(),
        bypass_allowed: allow_bypass,
        billing_account: billing.unwrap_or_else(|| account.clone()),
        billing_expires_ms,
    })
}

/// Interrompe (como o `Esc`) toda conversa em andamento que consome o plano de `account`, e
/// avisa na própria conversa o motivo. Devolve quantas foram interrompidas.
///
/// Usa `billing`, não `account`: uma conversa da Trabalho rodando com o plano da Pessoal para
/// quando a PESSOAL estoura, que é o plano que ela está gastando.
pub fn stop_account<R: Runtime>(app: &AppHandle<R>, account: &str, text: &str) -> usize {
    let lives: Vec<Arc<Live>> = state::lock(&chats(app).live).values().filter(|l| l.billing == account && l.handle.is_alive()).cloned().collect();
    let mut n = 0;
    for l in lives {
        if !state::lock(&l.st).busy {
            continue;
        }
        n += 1;
        emit(app, &l.tab_id, &ChatEvent::Notice { level: "warning".into(), text: text.to_string() });
        let h = l.handle.clone();
        tauri::async_runtime::spawn(async move {
            let _ = h.interrupt().await;
        });
    }
    n
}

/// Mantém o registro `borrowed_plans` de quem paga cada trecho de `session`.
///
/// `starting`: o processo subiu. Com plano emprestado, abre um trecho (uma vez por processo);
/// com o próprio plano, fecha qualquer trecho que tenha ficado aberto (app encerrado à força
/// no meio de uma conversa emprestada). `!starting`: o processo saiu, fecha o trecho.
/// Falhar aqui não pode derrubar a conversa: no pior caso o Consumo erra a conta desse trecho.
fn borrow_ledger<R: Runtime>(app: &AppHandle<R>, live: &Live, session: &str, starting: bool) {
    if session.is_empty() {
        return;
    }
    let agora = chrono::Utc::now().timestamp();
    let r = match (&live.lent, starting) {
        (Some((acct, org)), true) => {
            let mut st = state::lock(&live.st);
            if st.borrow_open {
                return;
            }
            st.borrow_open = true;
            drop(st);
            state::with_store(app, |s| s.open_borrow(session, acct, org, agora))
        }
        _ => state::with_store(app, |s| s.close_borrow(session, agora)),
    };
    if let Err(e) = r {
        eprintln!("aviso: não deu para registrar o plano emprestado de {session}: {e:#}");
    }
}

/// Folga mínima de validade para emprestar um token: menos que isso e a conversa cairia logo.
const BORROW_MIN_MS: i64 = 5 * 60_000;

/// Token de acesso da conta `acc`, para uma conversa de OUTRA pasta consumir o plano dela.
///
/// Só o token de ACESSO, nunca o de renovação. O CLI o recebe por `CLAUDE_CODE_OAUTH_TOKEN`,
/// usa e não grava em lugar nenhum: a pasta dona da conversa continua com o próprio login, e
/// cada pasta segue renovando o seu. Duas pastas girando o mesmo refresh token deslogariam
/// uma delas — por isso o Tandem nunca renova por conta própria.
///
/// O custo: o token emprestado vale o que ainda resta dele (cerca de horas). Quando expira, a
/// conversa precisa ser reiniciada, e o reinício relê a credencial já renovada pela conta dona.
fn borrowed_token(acc: &Account) -> CmdResult<(String, i64)> {
    let p = acc.dir().join(".credentials.json");
    let sem_login = || fail(format!("a conta '{}' não tem login nesta máquina. Faça login nela em Contas e tente de novo.", acc.name));
    let v = tandem_core::accounts::read_json(&p).map_err(|_| sem_login())?;
    let o = v.get("claudeAiOauth").ok_or_else(sem_login)?;
    let token = s(o, "accessToken").filter(|t| !t.is_empty()).ok_or_else(sem_login)?;
    let expira = o.get("expiresAt").and_then(Value::as_i64).unwrap_or(0);
    if expira < chrono::Utc::now().timestamp_millis() + BORROW_MIN_MS {
        return Err(fail(format!(
            "a credencial da conta '{}' expirou ou está para expirar. Use uma conversa dessa conta (ou refaça o login dela em Contas) para renovar, e tente de novo.",
            acc.name
        )));
    }
    Ok((token.to_string(), expira))
}

/// Imagem anexada pela UI (base64 sem o prefixo `data:`).
#[derive(Debug, Clone, Deserialize)]
pub struct ImageArg {
    pub media_type: String,
    pub data: String,
}

/// Envia uma mensagem (texto e imagens). Slash commands vão como texto (`/compact`).
/// Devolve o item do usuário já renderizado, para a UI mostrar na hora.
#[tauri::command(rename_all = "snake_case")]
pub async fn chat_send<R: Runtime>(app: AppHandle<R>, tab_id: String, text: String, images: Option<Vec<ImageArg>>) -> CmdResult<Item> {
    let live = alive_live(&app, &tab_id)?;
    // Limite de consumo do usuário: conta acima do teto não recebe mensagem nova.
    super::guard::check(&app, &live.billing)?;
    let images: Vec<ImageInput> = images.unwrap_or_default().into_iter().map(|i| ImageInput { media_type: i.media_type, data: i.data }).collect();
    if text.trim().is_empty() && images.is_empty() {
        return Err(fail("mensagem vazia"));
    }
    live.handle.send_user(&text, &images)?;
    {
        let mut st = state::lock(&live.st);
        st.busy = true;
        if st.title.is_none() && !text.trim().is_empty() {
            st.title = Some(tandem_core::sessions::truncate(&text, 80));
        }
    }
    let ts = Some(now_iso());
    let t = text.trim();
    if t.starts_with('/') && images.is_empty() {
        return Ok(Item::System { ts, level: "command".into(), html: escape(t) });
    }
    Ok(Item::User { uuid: String::new(), ts, html: markdown(t), images: images.len() as u32 })
}

/// Decisão do usuário num pedido de permissão (`{"type": "...", ...}`).
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum DecisionArg {
    /// Permitir uma vez (opcionalmente com a entrada editada).
    Allow {
        #[serde(default)]
        updated_input: Option<Value>,
    },
    /// Permitir sempre, com as sugestões do pedido. `destination` troca onde a regra é gravada.
    AllowAlways {
        #[serde(default)]
        destination: Option<String>,
    },
    /// Negar. Sem mensagem: nega e para o turno (como a extensão).
    Deny {
        #[serde(default)]
        message: Option<String>,
    },
    /// AskUserQuestion: pares (pergunta, resposta). multiSelect: rótulos juntos com ", ".
    Answers { answers: Vec<(String, String)> },
    /// ExitPlanMode: aprova e troca o modo (`acceptEdits` ou `default`).
    ApprovePlan { mode: String },
    /// ExitPlanMode: continua planejando, com comentário opcional.
    KeepPlanning {
        #[serde(default)]
        comment: Option<String>,
    },
}

#[tauri::command(rename_all = "snake_case")]
pub async fn chat_permission<R: Runtime>(app: AppHandle<R>, tab_id: String, request_id: String, decision: DecisionArg) -> CmdResult<()> {
    let live = alive_live(&app, &tab_id)?;
    let req = live
        .handle
        .pending_permissions()
        .into_iter()
        .find(|p| p.request_id == request_id)
        .ok_or_else(|| fail("este pedido de permissão já foi respondido ou cancelado"))?;
    let d = match decision {
        DecisionArg::Allow { updated_input: Some(i) } => PermissionDecision::allow_with_input(i),
        DecisionArg::Allow { updated_input: None } => PermissionDecision::allow(),
        DecisionArg::AllowAlways { destination } => {
            let d = PermissionDecision::allow_always(req.permission_suggestions.clone());
            match destination.as_deref().filter(|d| !d.is_empty()) {
                Some(dest) => d.with_destination(dest),
                None => d,
            }
        }
        DecisionArg::Deny { message } => match message.as_deref().map(str::trim).filter(|m| !m.is_empty()) {
            Some(m) => PermissionDecision::deny(m),
            None => PermissionDecision::deny_and_stop(),
        },
        DecisionArg::Answers { answers } => PermissionDecision::answer_questions(&req.input, answers),
        DecisionArg::ApprovePlan { mode } => {
            let m = PermissionMode::parse(&mode).ok_or_else(|| fail(format!("modo inválido: {mode}")))?;
            PermissionDecision::approve_plan(m)
        }
        DecisionArg::KeepPlanning { comment } => PermissionDecision::keep_planning(comment.as_deref()),
    };
    live.handle.respond_permission(&request_id, d)?;
    Ok(())
}

/// Interrompe o turno atual (Esc).
#[tauri::command(rename_all = "snake_case")]
pub async fn chat_interrupt<R: Runtime>(app: AppHandle<R>, tab_id: String) -> CmdResult<()> {
    let live = alive_live(&app, &tab_id)?;
    live.handle.interrupt().await?;
    Ok(())
}

/// Troca o modo de permissão. Sem processo, não faz nada (a UI guarda para o `chat_start`).
#[tauri::command(rename_all = "snake_case")]
pub async fn chat_set_mode<R: Runtime>(app: AppHandle<R>, tab_id: String, mode: String) -> CmdResult<()> {
    let m = PermissionMode::parse(&mode).ok_or_else(|| fail(format!("modo inválido: {mode}")))?;
    let Ok(live) = alive_live(&app, &tab_id) else { return Ok(()) };
    if m == PermissionMode::BypassPermissions {
        let cfg = state::config(&app);
        if !cfg.account(&live.account).is_some_and(bypass_allowed) {
            return Err(fail("o modo bypass está desativado nas configurações desta conta"));
        }
    }
    live.handle.set_permission_mode(m).await?;
    Ok(())
}

/// Troca o modelo (`None`/`"default"` = padrão da conta). Sem processo, não faz nada.
#[tauri::command(rename_all = "snake_case")]
pub async fn chat_set_model<R: Runtime>(app: AppHandle<R>, tab_id: String, model: Option<String>) -> CmdResult<()> {
    let Ok(live) = alive_live(&app, &tab_id) else { return Ok(()) };
    let model = model.filter(|m| !m.is_empty() && m != "default");
    live.handle.set_model(model.as_deref()).await?;
    Ok(())
}

/// Troca o esforço (`None` = padrão do modelo). Sem processo, não faz nada.
#[tauri::command(rename_all = "snake_case")]
pub async fn chat_set_effort<R: Runtime>(app: AppHandle<R>, tab_id: String, effort: Option<String>) -> CmdResult<()> {
    let Ok(live) = alive_live(&app, &tab_id) else { return Ok(()) };
    let effort = effort.filter(|e| !e.is_empty());
    live.handle.set_effort(effort.as_deref()).await?;
    Ok(())
}

/// Encerra o processo da aba (fecha o stdin e, se não sair a tempo, mata).
#[tauri::command(rename_all = "snake_case")]
pub async fn chat_close<R: Runtime>(app: AppHandle<R>, tab_id: String) -> CmdResult<()> {
    let live = state::lock(&chats(&app).live).remove(&tab_id);
    if let Some(l) = live {
        l.handle.shutdown(CLOSE_GRACE).await;
    }
    Ok(())
}

/// Estado atual da aba (para a UI se ressincronizar).
#[derive(Debug, Clone, Serialize)]
pub struct ChatState {
    pub alive: bool,
    pub busy: bool,
    pub session_id: Option<String>,
    pub model: Option<String>,
    pub permission_mode: Option<String>,
    pub pending: Vec<PermissionView>,
}

#[tauri::command(rename_all = "snake_case")]
pub async fn chat_state<R: Runtime>(app: AppHandle<R>, tab_id: String) -> CmdResult<Option<ChatState>> {
    let Some(l) = state::lock(&chats(&app).live).get(&tab_id).cloned() else { return Ok(None) };
    let busy = state::lock(&l.st).busy;
    Ok(Some(ChatState {
        alive: l.handle.is_alive(),
        busy,
        session_id: l.handle.session_id(),
        model: l.handle.model(),
        permission_mode: l.handle.permission_mode(),
        pending: l.handle.pending_permissions().iter().map(permission_view).collect(),
    }))
}

/// Capacidades para a aba: da sessão viva, do cache da conta ou de uma sondagem
/// (processo temporário só com `initialize`, sem mensagem e sem gastar tokens).
async fn caps_for<R: Runtime>(app: &AppHandle<R>, tab_id: &str, account: Option<&str>, cwd: Option<&str>) -> CmdResult<Caps> {
    if let Some(l) = state::lock(&chats(app).live).get(tab_id).cloned() {
        let c = caps_from(l.handle.initialize_response().as_ref(), l.handle.init_info().as_ref());
        if !c.commands.is_empty() {
            return Ok(c);
        }
    }
    let Some(account) = account else { return Ok(Caps::default()) };
    if let Some(c) = state::lock(&chats(app).caps).get(account).cloned() {
        return Ok(c);
    }
    let Some(cwd) = cwd.filter(|c| Path::new(c).is_dir()) else { return Ok(Caps::default()) };
    if !state::lock(&chats(app).probing).insert(account.to_string()) {
        // Já há uma sondagem desta conta em andamento.
        return Ok(Caps::default());
    }
    let cfg = state::config(app);
    let res = async {
        let acc = cfg.account(account).cloned().ok_or_else(|| fail(format!("conta '{account}' não existe")))?;
        let (h, _rx) = engine::spawn(&cfg, &acc, SpawnOptions { cwd: PathBuf::from(cwd), ..Default::default() }).await?;
        let caps = caps_from(h.initialize_response().as_ref(), None);
        h.shutdown(Duration::from_secs(2)).await;
        Ok::<_, crate::error::CmdError>(caps)
    }
    .await;
    state::lock(&chats(app).probing).remove(account);
    let caps = res?;
    state::lock(&chats(app).caps).insert(account.to_string(), caps.clone());
    Ok(caps)
}

/// Slash commands e skills (nome, descrição, dica de argumento).
#[tauri::command(rename_all = "snake_case")]
pub async fn chat_commands<R: Runtime>(
    app: AppHandle<R>,
    tab_id: String,
    account: Option<String>,
    cwd: Option<String>,
) -> CmdResult<Vec<CommandView>> {
    Ok(caps_for(&app, &tab_id, account.as_deref(), cwd.as_deref()).await?.commands)
}

/// Modelos disponíveis para a conta (com os níveis de esforço suportados).
#[tauri::command(rename_all = "snake_case")]
pub async fn chat_models<R: Runtime>(app: AppHandle<R>, tab_id: String, account: Option<String>, cwd: Option<String>) -> CmdResult<Vec<ModelView>> {
    Ok(caps_for(&app, &tab_id, account.as_deref(), cwd.as_deref()).await?.models)
}

/// Um pedido de permissão deve ser aprovado sem mostrar o cartão? Só ferramentas comuns, só
/// com a conversa em bypass e só com a opção ligada.
fn auto_approves(kind: &str, mode: Option<&str>, enabled: bool) -> bool {
    enabled && kind == "tool" && mode == Some("bypassPermissions")
}

/// A opção "aprovar sozinho em bypass" está ligada?
#[tauri::command(rename_all = "snake_case")]
pub async fn chat_bypass_auto_get<R: Runtime>(app: AppHandle<R>) -> CmdResult<bool> {
    Ok(state::config(&app).bypass_auto_approve)
}

/// Liga ou desliga a opção "aprovar sozinho em bypass" (vale para todas as conversas).
#[tauri::command(rename_all = "snake_case")]
pub async fn chat_bypass_auto_set<R: Runtime>(app: AppHandle<R>, enabled: bool) -> CmdResult<bool> {
    state::mutate_config(&app, |c| {
        c.bypass_auto_approve = enabled;
        Ok(())
    })?;
    Ok(enabled)
}

/// O modo bypass pode ser oferecido para esta conta?
#[tauri::command(rename_all = "snake_case")]
pub async fn chat_bypass_allowed<R: Runtime>(app: AppHandle<R>, account: String) -> CmdResult<bool> {
    let cfg = state::config(&app);
    Ok(cfg.account(&account).is_some_and(bypass_allowed))
}

/// Arquivos e pastas do projeto para @-menções (busca difusa, respeita `.gitignore`).
#[tauri::command(rename_all = "snake_case")]
pub async fn list_files(cwd: String, query: String, limit: Option<usize>) -> CmdResult<Vec<FileHit>> {
    let limit = limit.unwrap_or(40).clamp(1, 200);
    blocking(move || {
        let root = PathBuf::from(&cwd);
        if !root.is_dir() {
            anyhow::bail!("pasta do projeto não existe: {cwd}");
        }
        Ok(files::search(&root, &query, limit))
    })
    .await
}

/// Valida que `path` é um `.jsonl` **dentro** das pastas de conversa das contas.
///
/// É a única porta de entrada para ler transcrição por caminho vindo do JS: sem isto, uma UI
/// comprometida (ou um bug) poderia pedir qualquer arquivo do disco.
pub(crate) fn checked_session_path(cfg: &Config, path: &str) -> anyhow::Result<PathBuf> {
    let inside = cfg.accounts.iter().any(|a| paths::has_prefix(path, &a.projects_dir().to_string_lossy()));
    let p = PathBuf::from(path);
    if !inside || p.extension().is_none_or(|e| e != "jsonl") || path.contains("..") {
        anyhow::bail!("caminho fora das pastas de conversa das contas: {path}");
    }
    Ok(p)
}

/// Transcrição de uma conversa salva, como `load_transcript`, mas com os cards de edição
/// em diff (usa o `toolUseResult.structuredPatch` gravado no `.jsonl`).
#[tauri::command(rename_all = "snake_case")]
pub async fn chat_history<R: Runtime>(app: AppHandle<R>, path: String) -> CmdResult<Transcript> {
    blocking(move || {
        let cfg = state::config(&app);
        let p = checked_session_path(&cfg, &path)?;
        let lines = tandem_core::sessions::load_transcript(&p)?;
        let mut t = transcript::build(&lines);
        // tool_use_id -> (entrada, toolUseResult).
        let mut inputs: HashMap<String, Value> = HashMap::new();
        let mut results: HashMap<String, Value> = HashMap::new();
        for v in &lines {
            for b in v.pointer("/message/content").and_then(Value::as_array).into_iter().flatten() {
                match s(b, "type") {
                    Some("tool_use") => {
                        if let (Some(id), Some(inp)) = (s(b, "id"), b.get("input")) {
                            inputs.insert(id.to_string(), inp.clone());
                        }
                    }
                    Some("tool_result") => {
                        if let (Some(id), Some(r)) = (s(b, "tool_use_id"), v.get("toolUseResult").filter(|r| r.is_object())) {
                            results.insert(id.to_string(), r.clone());
                        }
                    }
                    _ => {}
                }
            }
        }
        for it in t.items.iter_mut() {
            let Item::Tool { id, .. } = it else { continue };
            let id = id.clone();
            if let Some(inp) = inputs.get(&id) {
                enhance_tool(it, inp, results.get(&id));
            }
        }
        Ok(t)
    })
    .await
}

// ---------------------------------------------------------------------------
// Imagens (visualizador de imagem da UI)
// ---------------------------------------------------------------------------

/// Imagem de uma mensagem, no mesmo formato que a UI manda em `chat_send`.
#[derive(Debug, Clone, Serialize)]
pub struct ImageData {
    pub media_type: String,
    /// Base64 **sem** o prefixo `data:`.
    pub data: String,
}

/// Teto para imagem lida do disco (anexo por referência de caminho).
const MAX_IMAGE_FILE: u64 = 12 * 1024 * 1024;

/// `media_type` pela extensão. `None` = não é imagem que a gente aceite.
fn image_media_type(p: &Path) -> Option<&'static str> {
    match p.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        _ => None,
    }
}

/// Lê uma imagem do disco e devolve em base64.
///
/// O caminho **não** vem do JavaScript — sai da anotação `[Image: source: …]` gravada pelo
/// próprio CLI na linha do `.jsonl` (ver `transcript::image_ref_paths`). Aceitar caminho da UI
/// aqui seria uma porta para ler qualquer arquivo do disco, que é justamente o que o
/// `checked_session_path` existe para impedir. Mesmo vindo do transcript, validamos extensão e
/// tamanho: o `.jsonl` é um arquivo em disco, e arquivo em disco é entrada externa.
fn read_image_file(caminho: &str) -> Option<ImageData> {
    let p = Path::new(caminho);
    let media_type = image_media_type(p)?;
    let meta = std::fs::metadata(p).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_IMAGE_FILE {
        return None;
    }
    let bytes = std::fs::read(p).ok()?;
    Some(ImageData { media_type: media_type.to_string(), data: b64_encode(&bytes) })
}

/// Blocos `image` de uma lista de conteúdo, em ordem.
fn images_in_content(content: Option<&Value>) -> Vec<ImageData> {
    let mut out = vec![];
    for b in content.and_then(Value::as_array).into_iter().flatten() {
        if s(b, "type") != Some("image") {
            continue;
        }
        // `{"type":"image","source":{"type":"base64","media_type":"image/png","data":"..."}}`
        let src = b.get("source");
        let (Some(mt), Some(d)) = (src.and_then(|x| s(x, "media_type")), src.and_then(|x| s(x, "data"))) else { continue };
        out.push(ImageData { media_type: mt.to_string(), data: d.to_string() });
    }
    out
}

/// Imagens (base64) de uma mensagem do histórico.
///
/// Existe porque o markdown que vai para a UI é sanitizado e **nunca** contém `<img>`
/// (`render.rs`), e a transcrição só carrega a CONTAGEM de imagens. O visualizador precisa dos
/// pixels, e eles vêm por aqui **sob demanda**: uma conversa com dezenas de capturas de tela tem
/// megabytes de base64, e mandar tudo junto com a transcrição deixaria a abertura lenta para
/// todo mundo — inclusive para quem nunca vai clicar numa imagem.
///
/// Três formas, porque o CLI grava as três:
/// 1. `uuid` + bloco `image` no topo do `content` — anexo normal de uma mensagem;
/// 2. `uuid` + anotação `[Image: source: <caminho>]` no texto — o anexo está no DISCO e o
///    `.jsonl` só aponta. O caminho é extraído aqui, nunca recebido do JS;
/// 3. `tool_use_id` — a imagem está ANINHADA no `tool_result` (um `Read` de `.png`), e aí ela
///    pertence ao cartão da ferramenta, não a uma mensagem.
///
/// Arquivo que sumiu é pulado em silêncio: uma imagem a menos não pode derrubar a transcrição.
#[tauri::command(rename_all = "snake_case")]
pub async fn chat_message_images<R: Runtime>(
    app: AppHandle<R>,
    path: String,
    uuid: Option<String>,
    tool_use_id: Option<String>,
) -> CmdResult<Vec<ImageData>> {
    blocking(move || {
        let cfg = state::config(&app);
        let p = checked_session_path(&cfg, &path)?;
        let uuid = uuid.filter(|u| !u.trim().is_empty());
        let tool_use_id = tool_use_id.filter(|t| !t.trim().is_empty());
        if uuid.is_none() && tool_use_id.is_none() {
            anyhow::bail!("sem uuid nem tool_use_id: não dá para achar as imagens");
        }
        let lines = tandem_core::sessions::load_transcript(&p)?;
        let mut out = vec![];

        // (3) Resultado de ferramenta: acha a linha que traz este `tool_use_id`.
        if let Some(id) = tool_use_id.as_deref() {
            for v in &lines {
                for b in v.pointer("/message/content").and_then(Value::as_array).into_iter().flatten() {
                    if s(b, "type") == Some("tool_result") && s(b, "tool_use_id") == Some(id) {
                        out.extend(images_in_content(b.get("content")));
                    }
                }
            }
            return Ok(out);
        }

        // (1) e (2): a linha da mensagem, pelo uuid — e só linha de USUÁRIO. Anexo nunca está
        // numa resposta do assistente, e a anotação `[Image: source: …]` pode aparecer no texto
        // dele (o modelo cita, ou foi induzido a escrever uma). Sem este filtro, pedir o uuid de
        // uma resposta faria o backend ler o caminho que o modelo escreveu.
        let Some(uuid) = uuid else { return Ok(out) };
        for v in lines.iter().filter(|v| s(v, "uuid") == Some(uuid.as_str()) && s(v, "type") == Some("user")) {
            let content = v.pointer("/message/content");
            out.extend(images_in_content(content));
            // A ordem bate com a contagem de `transcript.rs`: blocos `image` primeiro, depois
            // as anotações de caminho.
            for b in content.and_then(Value::as_array).into_iter().flatten().filter(|b| s(b, "type") == Some("text")) {
                for caminho in transcript::image_ref_paths(s(b, "text").unwrap_or("")) {
                    if let Some(img) = read_image_file(&caminho) {
                        out.push(img);
                    }
                }
            }
        }
        Ok(out)
    })
    .await
}

/// Codifica bytes em base64 padrão (com `=` no fim). Par do [`b64_decode`].
fn b64_encode(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for p in bytes.chunks(3) {
        let n = ((p[0] as u32) << 16) | ((*p.get(1).unwrap_or(&0) as u32) << 8) | *p.get(2).unwrap_or(&0) as u32;
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if p.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if p.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

/// Decodifica base64 padrão (tolera quebras de linha e falta de `=`).
///
/// Escrito à mão de propósito: são 20 linhas, e acrescentar o crate `base64` como dependência
/// direta do app só para salvar uma imagem não se paga.
fn b64_decode(text: &str) -> anyhow::Result<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in text.bytes() {
        let v: u32 = match c {
            b'A'..=b'Z' => (c - b'A') as u32,
            b'a'..=b'z' => (c - b'a') as u32 + 26,
            b'0'..=b'9' => (c - b'0') as u32 + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            b'\n' | b'\r' | b' ' | b'\t' => continue,
            _ => anyhow::bail!("base64 inválido na imagem"),
        };
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Ok(out)
}

/// Nome de arquivo seguro, com a extensão certa (o sugerido vem da UI, logo é entrada externa).
fn safe_image_name(suggested: &str, ext: &str) -> String {
    let base: String = suggested
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or("imagem")
        .chars()
        .map(|c| if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.') { c } else { '_' })
        .take(80)
        .collect();
    let base = base.trim().trim_matches('.');
    let stem = base.rsplit_once('.').map(|(s, _)| s).unwrap_or(base);
    let stem = if stem.is_empty() { "imagem" } else { stem };
    format!("{stem}.{ext}")
}

/// Abre o diálogo nativo de salvar e grava a imagem. `None` = o usuário cancelou.
///
/// O diálogo é nativo (do Rust), e não um `<a download>` do WebView: o WebView2 baixaria para a
/// pasta de downloads sem deixar escolher onde, e com nome gerado.
#[tauri::command(rename_all = "snake_case")]
pub async fn chat_save_image<R: Runtime>(app: AppHandle<R>, media_type: String, data: String, suggested_name: String) -> CmdResult<Option<String>> {
    let bytes = b64_decode(&data)?;
    if bytes.is_empty() {
        return Err(fail("imagem vazia"));
    }
    blocking(move || {
        use tauri_plugin_dialog::DialogExt;
        let ext = match media_type.as_str() {
            "image/png" => "png",
            "image/jpeg" => "jpg",
            "image/gif" => "gif",
            "image/webp" => "webp",
            other => anyhow::bail!("formato de imagem não suportado: {other}"),
        };
        let name = safe_image_name(&suggested_name, ext);
        // `blocking_*` só pode rodar fora da thread principal: estamos dentro de `blocking`.
        let escolha = app.dialog().file().set_title("Salvar imagem").set_file_name(&name).add_filter("Imagem", &[ext]).blocking_save_file();
        let Some(f) = escolha else { return Ok(None) };
        let p = f.into_path()?;
        std::fs::write(&p, &bytes)?;
        Ok(Some(p.to_string_lossy().into_owned()))
    })
    .await
}

/// Mapa de agentes da conversa: a raiz e os sub-agentes, com duração, tokens e modelo de cada
/// um, lidos do disco (ver `commands/chat/agents.rs`). A UI completa com o estado AO VIVO que
/// já recebe pelo `chat-event`.
#[tauri::command(rename_all = "snake_case")]
pub async fn chat_agents_map<R: Runtime>(app: AppHandle<R>, path: String) -> CmdResult<AgentsMap> {
    blocking(move || agents::map_checked(&app, &path)).await
}

/// Encerra os processos das conversas abertas na janela `window` (a janela fechou): fecha os
/// stdins, espera um pouco e mata o resto. Quem chama é `window::closed`.
pub fn shutdown_window<R: Runtime>(app: &AppHandle<R>, window: &str) {
    let chats = chats(app);
    let lives: Vec<Arc<Live>> = {
        let mut map = state::lock(&chats.live);
        let ids: Vec<String> = map.iter().filter(|(_, l)| l.window == window).map(|(k, _)| k.clone()).collect();
        ids.iter().filter_map(|k| map.remove(k)).collect()
    };
    if lives.is_empty() {
        return;
    }
    for l in &lives {
        l.handle.close_stdin();
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    while lives.iter().any(|l| l.handle.is_alive()) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    for l in lives.iter().filter(|l| l.handle.is_alive()) {
        // Mata a árvore (MCPs, shells) e não só o claude.exe.
        #[cfg(windows)]
        if let Some(pid) = l.handle.pid() {
            use std::os::windows::process::CommandExt;
            let _ = std::process::Command::new("taskkill").args(["/PID", &pid.to_string(), "/T", "/F"]).creation_flags(0x0800_0000).status();
        }
        l.handle.kill();
    }
}

/// Registra o estado do chat. O encerramento ao fechar uma janela fica em `window::closed`.
pub fn setup<R: Runtime>(app: &mut tauri::App<R>) -> anyhow::Result<()> {
    app.manage(Chats::default());
    Ok(())
}

command_group!(
    chat_start,
    chat_send,
    chat_permission,
    chat_interrupt,
    chat_set_mode,
    chat_set_model,
    chat_set_effort,
    chat_close,
    chat_state,
    chat_commands,
    chat_models,
    chat_bypass_allowed,
    chat_bypass_auto_get,
    chat_bypass_auto_set,
    list_files,
    chat_history,
    chat_message_images,
    chat_save_image,
    chat_agents_map,
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_approve_only_tools_in_bypass_with_option_on() {
        assert!(auto_approves("tool", Some("bypassPermissions"), true));
        // Opção desligada: o cartão aparece, como sempre.
        assert!(!auto_approves("tool", Some("bypassPermissions"), false));
        // Fora do bypass a opção não vale.
        assert!(!auto_approves("tool", Some("default"), true));
        assert!(!auto_approves("tool", Some("acceptEdits"), true));
        assert!(!auto_approves("tool", None, true));
        // Pergunta e plano precisam da pessoa.
        assert!(!auto_approves("question", Some("bypassPermissions"), true));
        assert!(!auto_approves("plan", Some("bypassPermissions"), true));
    }

    #[test]
    fn suggestion_labels() {
        let a = suggestion_label(
            &json!({"type":"addRules","rules":[{"toolName":"Bash","ruleContent":"npm test:*"}],"behavior":"allow","destination":"localSettings"}),
        );
        assert_eq!(a, "Sempre permitir Bash(npm test:*) neste projeto (só nesta máquina)");
        let b = suggestion_label(&json!({"type":"setMode","mode":"acceptEdits","destination":"session"}));
        assert_eq!(b, "Aceitar edições automaticamente nesta sessão");
    }

    #[test]
    fn decision_arg_shapes() {
        let d: DecisionArg = serde_json::from_value(json!({"type":"answers","answers":[["Cor?","Azul"]]})).unwrap();
        assert!(matches!(d, DecisionArg::Answers { answers } if answers[0].1 == "Azul"));
        let d: DecisionArg = serde_json::from_value(json!({"type":"deny"})).unwrap();
        assert!(matches!(d, DecisionArg::Deny { message: None }));
        let d: DecisionArg = serde_json::from_value(json!({"type":"approve_plan","mode":"acceptEdits"})).unwrap();
        assert!(matches!(d, DecisionArg::ApprovePlan { .. }));
    }

    #[test]
    fn chat_event_serializes_with_kind_and_data() {
        let v = serde_json::to_value(ChatEvent::TextDelta { index: 0, text: "oi".into() }).unwrap();
        assert_eq!(v, json!({"kind":"text_delta","data":{"index":0,"text":"oi"}}));
        let it = Item::System { ts: None, level: "info".into(), html: "x".into() };
        let v = serde_json::to_value(ChatEvent::Item { key: "k".into(), item: it }).unwrap();
        assert_eq!(v["data"]["item"]["kind"], "system");
    }

    #[test]
    fn base64_round_trip() {
        // "oi" -> "b2k=" (com padding) e "b2k" (sem) dão os mesmos bytes.
        assert_eq!(b64_decode("b2k=").unwrap(), b"oi");
        assert_eq!(b64_decode("b2k").unwrap(), b"oi");
        // Um PNG de 1x1 começa sempre com a assinatura \x89PNG.
        let png = b64_decode("iVBORw0KGgoAAAANSUhEUg==").unwrap();
        assert_eq!(&png[..4], b"\x89PNG");
        // Quebras de linha no meio do base64 (como o `.jsonl` às vezes traz) não quebram.
        assert_eq!(b64_decode("b2\n k=").unwrap(), b"oi");
        assert!(b64_decode("não é base64").is_err());
    }

    #[test]
    fn base64_encode_round_trips() {
        for amostra in [&b""[..], b"o", b"oi", b"oi!", b"\x89PNG\r\n\x1a\n\x00\x01\xff"] {
            let texto = b64_encode(amostra);
            assert_eq!(b64_decode(&texto).unwrap(), amostra, "falhou em {amostra:?} -> {texto}");
            assert_eq!(texto.len() % 4, 0, "base64 tem de sair em blocos de 4: {texto}");
        }
        assert_eq!(b64_encode(b"oi"), "b2k=");
    }

    #[test]
    fn only_known_image_extensions_are_read() {
        assert_eq!(image_media_type(Path::new("a.PNG")), Some("image/png"));
        assert_eq!(image_media_type(Path::new("a.jpeg")), Some("image/jpeg"));
        // Nada de ler arquivo arbitrário só porque o caminho apareceu numa anotação.
        assert_eq!(image_media_type(Path::new("segredo.txt")), None);
        assert_eq!(image_media_type(Path::new("a.exe")), None);
        assert_eq!(image_media_type(Path::new("sem_extensao")), None);
        assert!(read_image_file("C:\\nao\\existe\\a.png").is_none());
    }

    #[test]
    fn image_file_names_are_sanitized() {
        assert_eq!(safe_image_name("captura.png", "png"), "captura.png");
        assert_eq!(safe_image_name("..\\..\\windows\\system32\\x", "png"), "x.png");
        assert_eq!(safe_image_name("foto:1*?.jpeg", "jpg"), "foto_1__.jpg");
        assert_eq!(safe_image_name("", "webp"), "imagem.webp");
    }

    #[test]
    fn session_path_must_be_inside_account_folders() {
        let cfg = Config::default();
        // Sem contas nenhum caminho vale, e a mensagem diz por quê.
        let e = checked_session_path(&cfg, "C:\\qualquer\\coisa.jsonl").unwrap_err();
        assert!(e.to_string().contains("fora das pastas de conversa"));
        assert!(checked_session_path(&cfg, "C:\\x\\..\\y.jsonl").is_err());
    }

    #[test]
    fn plan_and_edit_permission_views() {
        let req = PermissionRequest::from_request(
            "r1",
            &json!({"subtype":"can_use_tool","tool_name":"ExitPlanMode","input":{"plan":"# Plano\n- a","planFilePath":"C:\\p.md"},"tool_use_id":"t"}),
        );
        let v = permission_view(&req);
        assert_eq!(v.kind, "plan");
        assert!(v.plan_html.unwrap().contains("<h1>"));
        let req = PermissionRequest::from_request(
            "r2",
            &json!({"subtype":"can_use_tool","tool_name":"Edit","input":{"file_path":"a.rs","old_string":"a","new_string":"b"},"tool_use_id":"t",
                    "permission_suggestions":[{"type":"setMode","mode":"acceptEdits","destination":"session"}]}),
        );
        let v = permission_view(&req);
        assert!(v.input_html.contains("class=\"diff\""), "{}", v.input_html);
        assert_eq!(v.suggestions.len(), 1);
    }
}
