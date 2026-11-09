//! Tipos do chat ao vivo. Espelham o JSON de `src-tauri/src/commands/chat.rs`
//! (evento `chat-event` e respostas dos comandos `chat_*`).

use crate::types::Item;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Payload do evento `chat-event`.
#[derive(Debug, Clone, Deserialize)]
pub struct ChatEventMsg {
    pub tab_id: String,
    pub event: ChatEvent,
}

/// Evento de uma aba (`{"kind": "...", "data": ...}`).
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", content = "data", rename_all = "snake_case")]
pub enum ChatEvent {
    Init {
        session_id: String,
        model: String,
        permission_mode: String,
        #[serde(default)]
        #[allow(dead_code)]
        cwd: String,
        #[serde(default)]
        version: String,
    },
    Session {
        session_id: String,
        path: Option<String>,
        title: Option<String>,
    },
    Status {
        status: Option<String>,
        permission_mode: Option<String>,
    },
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
    StreamHtml {
        index: u64,
        thinking: bool,
        len: usize,
        html: String,
    },
    ThinkingTokens {
        estimated: u64,
    },
    BlockStop {
        #[allow(dead_code)]
        index: u64,
    },
    Item {
        key: String,
        item: Item,
    },
    Permission(PermissionView),
    PermissionCancelled {
        request_id: String,
    },
    Result(ResultView),
    RateLimit {
        status: String,
        limit_type: Option<String>,
        resets_at: Option<i64>,
        utilization: Option<f64>,
    },
    Notice {
        level: String,
        text: String,
    },
    Stderr {
        line: String,
    },
    Exited {
        code: Option<i32>,
        stderr: Vec<String>,
    },
}

/// Pedido de permissão (ferramenta, plano ou pergunta).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct PermissionView {
    pub request_id: String,
    pub tool_name: String,
    pub display_name: String,
    pub title: Option<String>,
    pub description: Option<String>,
    pub decision_reason: Option<String>,
    pub blocked_path: Option<String>,
    /// `tool` | `plan` | `question`.
    pub kind: String,
    pub summary: String,
    pub input_html: String,
    pub plan_html: Option<String>,
    pub plan_file: Option<String>,
    pub suggestions: Vec<String>,
    pub can_always: bool,
    pub default_to_no: bool,
    pub agent_id: Option<String>,
    pub input: Value,
}

/// Fim de turno.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct ResultView {
    pub subtype: String,
    pub is_error: bool,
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

/// Resposta do `chat_start`.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct StartInfo {
    pub session_id: Option<String>,
    pub model: Option<String>,
    pub permission_mode: Option<String>,
    #[allow(dead_code)]
    pub pid: Option<u32>,
    pub bypass_allowed: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct CommandView {
    pub name: String,
    pub description: String,
    pub argument_hint: String,
    /// `command` | `skill`.
    pub kind: String,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct ModelView {
    pub value: String,
    pub display_name: String,
    pub description: String,
    pub resolved: Option<String>,
    pub effort_levels: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct FileHit {
    pub path: String,
    pub is_dir: bool,
}

/// Imagem anexada no composer.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ImageAtt {
    pub media_type: String,
    /// Base64 sem prefixo.
    pub data: String,
    /// `data:` URL para a miniatura (não vai para o backend).
    #[serde(skip)]
    pub url: String,
    #[serde(skip)]
    pub name: String,
}

/// Mensagem aguardando o fim do turno atual.
#[derive(Debug, Clone, PartialEq)]
pub struct Outgoing {
    pub id: u32,
    pub text: String,
    pub images: Vec<ImageAtt>,
}

/// Bloco da resposta em streaming.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LiveBlock {
    pub index: u64,
    pub thinking: bool,
    /// Texto cru recebido até agora.
    pub raw: String,
    /// Último markdown renderizado pelo backend e quantos bytes de `raw` ele cobre.
    pub html: Option<(usize, String)>,
}

/// Item exibido na lista, com a chave usada para atualizar (ex.: card da ferramenta).
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub key: String,
    pub item: Item,
}

/// Processo que terminou.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ExitInfo {
    pub code: Option<i32>,
    pub stderr: Vec<String>,
}

/// Aviso de limite do plano (só quando não está `allowed`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RateInfo {
    pub status: String,
    pub limit_type: Option<String>,
    pub resets_at: Option<i64>,
    pub utilization: Option<f64>,
}
