//! Tipos do protocolo `stream-json` do CLI (`claude -p --input-format stream-json
//! --output-format stream-json --verbose`), incluindo o protocolo de controle
//! (`control_request` / `control_response`) usado pelo Claude Agent SDK e pela extensão do VS Code.
//!
//! Tudo é tolerante a campos desconhecidos: os structs tipados guardam só o que o app usa
//! e cada mensagem mantém também o `Value` cru, para a UI ler qualquer campo novo.
//!
//! Formatos validados contra o CLI 2.1.310 (ver `tests/fixtures/*.jsonl`).

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

// ---------------------------------------------------------------------------
// Entrada (stdin do CLI)
// ---------------------------------------------------------------------------

/// Imagem anexada a uma mensagem do usuário (bloco `image` base64 da API).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ImageInput {
    /// `image/png`, `image/jpeg`, `image/gif` ou `image/webp`.
    pub media_type: String,
    /// Conteúdo em base64 (sem o prefixo `data:...;base64,`).
    pub data: String,
}

/// Mensagem do usuário: `{"type":"user","message":{"role":"user","content":[...]},...}`.
/// O texto vem primeiro e as imagens depois (mesma ordem que a extensão do VS Code usa).
/// Slash commands (`/compact`, `/context`, skills, comandos custom) vão como texto puro.
pub fn user_message(text: &str, images: &[ImageInput]) -> Value {
    let mut content = Vec::with_capacity(images.len() + 1);
    for img in images {
        content.push(json!({
            "type": "image",
            "source": { "type": "base64", "media_type": img.media_type, "data": img.data }
        }));
    }
    if !text.is_empty() || content.is_empty() {
        content.insert(0, json!({ "type": "text", "text": text }));
    }
    json!({
        "type": "user",
        "session_id": "",
        "message": { "role": "user", "content": content },
        "parent_tool_use_id": null
    })
}

/// Pedido de controle enviado por nós ao CLI (initialize, interrupt, set_model...).
pub fn control_request(request_id: &str, request: Value) -> Value {
    json!({ "type": "control_request", "request_id": request_id, "request": request })
}

/// Resposta de sucesso a um `control_request` vindo do CLI (ex.: `can_use_tool`).
pub fn control_response_success(request_id: &str, response: Value) -> Value {
    json!({
        "type": "control_response",
        "response": { "subtype": "success", "request_id": request_id, "response": response }
    })
}

/// Resposta de erro a um `control_request` vindo do CLI (subtipo que não tratamos).
pub fn control_response_error(request_id: &str, error: &str) -> Value {
    json!({
        "type": "control_response",
        "response": { "subtype": "error", "request_id": request_id, "error": error }
    })
}

/// Corpo do `initialize`. Sem hooks nem servidores MCP do SDK: o app usa só o que a conta
/// já tem configurado (settings, plugins, MCP), igual ao terminal.
pub fn initialize_request() -> Value {
    json!({ "subtype": "initialize" })
}

// ---------------------------------------------------------------------------
// Modos de permissão
// ---------------------------------------------------------------------------

/// Modo de permissão da sessão. O CLI 2.1.310 aceita `default` (alias oculto de `manual`).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
pub enum PermissionMode {
    /// Pergunta antes de ferramentas perigosas (no CLI novo também se chama `manual`).
    #[default]
    #[serde(alias = "manual")]
    Default,
    AcceptEdits,
    Plan,
    BypassPermissions,
    /// Nega o que não estiver pré-aprovado, sem perguntar.
    DontAsk,
    /// Classificador decide (nem toda conta tem).
    Auto,
}

impl PermissionMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::AcceptEdits => "acceptEdits",
            Self::Plan => "plan",
            Self::BypassPermissions => "bypassPermissions",
            Self::DontAsk => "dontAsk",
            Self::Auto => "auto",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        serde_json::from_value(Value::String(s.to_string())).ok()
    }
}

impl std::fmt::Display for PermissionMode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

// ---------------------------------------------------------------------------
// Saída (stdout do CLI)
// ---------------------------------------------------------------------------

/// Uma linha do stdout já classificada pelo campo `type`.
#[derive(Debug, Clone, PartialEq)]
pub enum Incoming {
    /// `type: "system"` (init, status, compact_boundary, hook_started, api_retry...).
    System {
        subtype: String,
        raw: Value,
    },
    /// `type: "stream_event"`: evento cru da API de streaming (`content_block_delta` etc.).
    StreamEvent {
        event: Value,
        parent_tool_use_id: Option<String>,
        raw: Value,
    },
    /// `type: "assistant"`: mensagem completa (um bloco de conteúdo por mensagem no CLI).
    Assistant(Value),
    /// `type: "user"`: resultados de ferramenta (`tool_result`) ou eco/replay do usuário.
    User(Value),
    /// `type: "result"`: fim do turno, com custo, uso e duração.
    Result(Value),
    /// `type: "rate_limit_event"`: status dos limites do plano.
    RateLimit(Value),
    /// Pedido do CLI para nós (ex.: `can_use_tool`).
    ControlRequest {
        request_id: String,
        subtype: String,
        request: Value,
        raw: Value,
    },
    /// Resposta do CLI a um pedido nosso.
    ControlResponse {
        request_id: String,
        ok: bool,
        response: Value,
        error: Option<String>,
        raw: Value,
    },
    /// O CLI desistiu de um pedido que fez (ex.: `can_use_tool` após interrupt).
    ControlCancel {
        request_id: String,
        raw: Value,
    },
    KeepAlive,
    /// Qualquer outro `type` (tool_progress, prompt_suggestion, ...).
    Other(Value),
}

fn s(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(Value::as_str).map(str::to_string)
}

impl Incoming {
    /// Classifica uma linha JSON do stdout. Nunca falha: o desconhecido vira `Other`.
    pub fn parse(v: Value) -> Self {
        match v.get("type").and_then(Value::as_str).unwrap_or("") {
            "system" => Self::System { subtype: s(&v, "subtype").unwrap_or_default(), raw: v },
            "stream_event" => {
                Self::StreamEvent { event: v.get("event").cloned().unwrap_or(Value::Null), parent_tool_use_id: s(&v, "parent_tool_use_id"), raw: v }
            }
            "assistant" => Self::Assistant(v),
            "user" => Self::User(v),
            "result" => Self::Result(v),
            "rate_limit_event" => Self::RateLimit(v),
            "control_request" => {
                let request = v.get("request").cloned().unwrap_or(Value::Null);
                Self::ControlRequest {
                    request_id: s(&v, "request_id").unwrap_or_default(),
                    subtype: s(&request, "subtype").unwrap_or_default(),
                    request,
                    raw: v,
                }
            }
            "control_response" => {
                let r = v.get("response").cloned().unwrap_or(Value::Null);
                Self::ControlResponse {
                    request_id: s(&r, "request_id").unwrap_or_default(),
                    ok: r.get("subtype").and_then(Value::as_str) == Some("success"),
                    response: r.get("response").cloned().unwrap_or(Value::Null),
                    error: s(&r, "error"),
                    raw: v,
                }
            }
            "control_cancel_request" => Self::ControlCancel { request_id: s(&v, "request_id").unwrap_or_default(), raw: v },
            "keep_alive" => Self::KeepAlive,
            _ => Self::Other(v),
        }
    }

    pub fn parse_line(line: &str) -> serde_json::Result<Self> {
        Ok(Self::parse(serde_json::from_str(line)?))
    }
}

/// Dados úteis do `system/init` (emitido no começo de cada turno).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct InitInfo {
    pub session_id: String,
    pub cwd: String,
    pub model: String,
    #[serde(rename = "permissionMode")]
    pub permission_mode: String,
    pub tools: Vec<String>,
    /// Nomes sem a barra (ex.: `compact`, `context`, `review`, skills e comandos custom).
    pub slash_commands: Vec<String>,
    pub skills: Vec<String>,
    pub agents: Vec<String>,
    pub mcp_servers: Vec<McpServerStatus>,
    pub plugins: Vec<Value>,
    pub claude_code_version: String,
    #[serde(rename = "apiKeySource")]
    pub api_key_source: String,
    pub output_style: String,
    pub effort: Option<String>,
    pub fast_mode_state: Option<String>,
    /// Mensagem completa, para campos não mapeados.
    #[serde(skip_deserializing)]
    pub raw: Value,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct McpServerStatus {
    pub name: String,
    pub status: String,
}

impl InitInfo {
    pub fn from_value(v: &Value) -> Self {
        let mut i: InitInfo = serde_json::from_value(v.clone()).unwrap_or_default();
        i.raw = v.clone();
        i
    }
}

/// Uso de tokens (formato da API). Campos ausentes viram zero.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_creation_input_tokens: u64,
    pub cache_read_input_tokens: u64,
}

/// Dados do `result` (fim de cada turno).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ResultInfo {
    /// `success`, `error_during_execution` (ex.: interrupt), `error_max_turns`, `error_max_budget_usd`...
    pub subtype: String,
    pub is_error: bool,
    pub session_id: String,
    pub duration_ms: u64,
    pub duration_api_ms: u64,
    pub num_turns: u64,
    /// Texto final do assistente (só em `success`).
    pub result: Option<String>,
    pub total_cost_usd: f64,
    pub usage: Usage,
    /// Uso por modelo (`{"claude-haiku-...": {inputTokens, outputTokens, costUSD, contextWindow...}}`).
    #[serde(rename = "modelUsage")]
    pub model_usage: Value,
    pub permission_denials: Vec<Value>,
    /// Mensagens de erro (em `error_*`).
    pub errors: Vec<String>,
    pub stop_reason: Option<String>,
    #[serde(skip_deserializing)]
    pub raw: Value,
}

impl ResultInfo {
    pub fn from_value(v: &Value) -> Self {
        let mut r: ResultInfo = serde_json::from_value(v.clone()).unwrap_or_default();
        r.raw = v.clone();
        r
    }
}

/// Pedido `can_use_tool` (o CLI quer saber se pode rodar uma ferramenta).
/// AskUserQuestion e ExitPlanMode também chegam assim.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PermissionRequest {
    /// Id do `control_request` (usar em `respond_permission`).
    #[serde(skip_deserializing)]
    pub request_id: String,
    pub tool_name: String,
    pub input: Value,
    pub tool_use_id: String,
    /// Regras sugeridas para "sempre permitir" (`PermissionUpdate[]` do SDK).
    pub permission_suggestions: Vec<Value>,
    pub title: Option<String>,
    pub display_name: Option<String>,
    pub description: Option<String>,
    pub decision_reason: Option<String>,
    pub blocked_path: Option<String>,
    /// Sub-agente que pediu (quando não é a conversa principal).
    pub agent_id: Option<String>,
    /// O CLI pede para não oferecer "sempre permitir".
    pub suppress_always_allow_rule: Option<bool>,
    /// O CLI sugere que o padrão do diálogo seja "não".
    pub default_to_no: Option<bool>,
    #[serde(skip_deserializing)]
    pub raw: Value,
}

impl PermissionRequest {
    pub fn from_request(request_id: &str, request: &Value) -> Self {
        let mut p: PermissionRequest = serde_json::from_value(request.clone()).unwrap_or_default();
        p.request_id = request_id.to_string();
        if p.input.is_null() {
            p.input = Value::Object(Map::new());
        }
        p.raw = request.clone();
        p
    }

    pub fn is_ask_user_question(&self) -> bool {
        self.tool_name == "AskUserQuestion"
    }

    pub fn is_exit_plan_mode(&self) -> bool {
        self.tool_name == "ExitPlanMode"
    }

    /// Texto do plano no ExitPlanMode (`input.plan`).
    pub fn plan(&self) -> Option<&str> {
        self.input.get("plan").and_then(Value::as_str)
    }
}

/// Item da lista de comandos devolvida pelo `initialize` (com descrição e dica de argumento).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SlashCommand {
    pub name: String,
    pub description: String,
    #[serde(rename = "argumentHint")]
    pub argument_hint: String,
    pub aliases: Vec<String>,
    pub builtin: Option<bool>,
}

/// Resposta do `initialize`: comandos, modelos disponíveis e conta.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct InitializeResponse {
    pub commands: Vec<SlashCommand>,
    pub agents: Vec<Value>,
    pub models: Vec<ModelInfo>,
    pub account: Value,
    pub output_style: String,
    pub available_output_styles: Vec<String>,
    pub claude_code_version: Option<String>,
    pub pid: Option<u64>,
    /// Modo de permissão vigente quando o processo respondeu.
    pub current_permission_mode: Option<String>,
    #[serde(skip_deserializing)]
    pub raw: Value,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ModelInfo {
    pub value: String,
    #[serde(rename = "displayName")]
    pub display_name: String,
    pub description: String,
    /// Id real do modelo por trás do alias (ex.: `haiku` -> `claude-haiku-5-5`).
    #[serde(rename = "resolvedModel")]
    pub resolved_model: Option<String>,
    #[serde(rename = "supportsEffort")]
    pub supports_effort: Option<bool>,
    #[serde(rename = "supportedEffortLevels")]
    pub supported_effort_levels: Vec<String>,
}

impl InitializeResponse {
    pub fn from_value(v: &Value) -> Self {
        let mut r: InitializeResponse = serde_json::from_value(v.clone()).unwrap_or_default();
        r.raw = v.clone();
        r
    }
}

// ---------------------------------------------------------------------------
// Helpers de streaming
// ---------------------------------------------------------------------------

/// Delta extraído de um `stream_event`.
#[derive(Debug, Clone, PartialEq)]
pub enum StreamDelta {
    Text { index: u64, text: String },
    Thinking { index: u64, text: String },
}

/// Extrai delta de texto/thinking de um evento `content_block_delta`.
pub fn stream_delta(event: &Value) -> Option<StreamDelta> {
    if event.get("type")?.as_str()? != "content_block_delta" {
        return None;
    }
    let index = event.get("index").and_then(Value::as_u64).unwrap_or(0);
    let d = event.get("delta")?;
    match d.get("type")?.as_str()? {
        "text_delta" => Some(StreamDelta::Text { index, text: d.get("text")?.as_str()?.to_string() }),
        "thinking_delta" => Some(StreamDelta::Thinking { index, text: d.get("thinking")?.as_str()?.to_string() }),
        _ => None,
    }
}

/// `true` se a mensagem `user` traz algum bloco `tool_result`.
pub fn has_tool_result(user_msg: &Value) -> bool {
    user_msg
        .pointer("/message/content")
        .and_then(Value::as_array)
        .is_some_and(|c| c.iter().any(|b| b.get("type").and_then(Value::as_str) == Some("tool_result")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_message_shape() {
        let m = user_message("oi", &[ImageInput { media_type: "image/png".into(), data: "AAAA".into() }]);
        assert_eq!(m["type"], "user");
        assert_eq!(m["message"]["role"], "user");
        let c = m["message"]["content"].as_array().unwrap();
        assert_eq!(c[0]["type"], "text");
        assert_eq!(c[1]["source"]["type"], "base64");
        assert!(m["parent_tool_use_id"].is_null());
    }

    #[test]
    fn permission_mode_names() {
        assert_eq!(PermissionMode::parse("manual"), Some(PermissionMode::Default));
        assert_eq!(PermissionMode::parse("acceptEdits"), Some(PermissionMode::AcceptEdits));
        assert_eq!(PermissionMode::Plan.as_str(), "plan");
        assert_eq!(PermissionMode::parse("x"), None);
    }

    #[test]
    fn parse_control_response() {
        let v = json!({"type":"control_response","response":{"subtype":"error","request_id":"r1","error":"boom"}});
        match Incoming::parse(v) {
            Incoming::ControlResponse { request_id, ok, error, .. } => {
                assert_eq!(request_id, "r1");
                assert!(!ok);
                assert_eq!(error.as_deref(), Some("boom"));
            }
            o => panic!("{o:?}"),
        }
    }
}
