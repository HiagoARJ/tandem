//! Tipos compartilhados com o backend (espelham o JSON dos comandos Tauri em
//! `src-tauri/src/commands/*.rs`) e tipos de navegação da UI (abas).
//! Os campos usam `#[serde(default)]` para tolerar campos novos/ausentes.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

// ---------- Contas (`list_accounts`, `get_config`, ...) ----------

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Identity {
    pub email: Option<String>,
    pub organization: Option<String>,
    pub account_uuid: Option<String>,
    pub organization_uuid: Option<String>,
}

/// Janela de limite do plano (5h, semanal...).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LimitWindow {
    /// `five_hour`, `seven_day`, `seven_day_opus`, `seven_day_sonnet`, ...
    pub kind: String,
    pub label: String,
    pub percent: f64,
    /// ISO 8601.
    pub resets_at: Option<String>,
    /// `normal`, `warning`, `critical`...
    pub severity: Option<String>,
    pub hours: f64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ExtraUsage {
    pub enabled: bool,
    pub used: f64,
    pub limit: f64,
    pub percent: f64,
    pub currency: String,
    pub disabled_reason: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Limits {
    pub account: String,
    /// Quando o CLI gravou o cache (ms desde 1970).
    pub fetched_ms: i64,
    /// O cache pertence a outra identidade (dado não confiável para esta conta).
    pub other_identity: bool,
    pub windows: Vec<LimitWindow>,
    pub extra: Option<ExtraUsage>,
    /// (superfície, %) da semana: Claude Code, Chats, Cowork...
    pub breakdown: Vec<(String, f64)>,
}

impl Limits {
    pub fn window(&self, kind: &str) -> Option<&LimitWindow> {
        self.windows.iter().find(|w| w.kind == kind)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AccountView {
    pub id: String,
    pub name: String,
    pub color: String,
    pub config_dir: String,
    pub dir: String,
    pub is_default: bool,
    pub default_model: Option<String>,
    pub dir_exists: bool,
    pub has_credentials: bool,
    pub identity: Option<Identity>,
    pub rules: Vec<String>,
    pub limits: Option<Limits>,
    pub login_in_progress: bool,
}

impl AccountView {
    /// "email (org)" ou "não logado".
    pub fn identity_label(&self) -> String {
        match &self.identity {
            Some(Identity { email: Some(e), organization: Some(o), .. }) => format!("{e} · {o}"),
            Some(Identity { email: Some(e), .. }) => e.clone(),
            _ => "não logado".into(),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rule {
    pub prefix: String,
    pub account: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ConfigView {
    pub config_path: String,
    pub default_account: String,
    pub claude_path: Option<String>,
    pub claude_exe: Option<String>,
    pub claude_exe_error: Option<String>,
    pub rules: Vec<Rule>,
    /// projeto -> id da conta.
    pub overrides: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AddAccountResult {
    pub account: AccountView,
    pub log: Vec<String>,
}

// ---------- Conversas (`list_projects`) ----------

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionItem {
    pub id: String,
    pub account: String,
    /// Caminho do `.jsonl` (argumento de `load_transcript`).
    pub path: String,
    pub title: String,
    pub custom_title: Option<String>,
    pub first_prompt: Option<String>,
    pub started: Option<String>,
    pub updated: Option<String>,
    pub prompts: u32,
    pub assistant_messages: u32,
    pub size: u64,
    pub pinned: bool,
    pub archived: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectNode {
    pub path: String,
    pub name: String,
    pub updated: Option<String>,
    pub also_in: Vec<String>,
    pub override_account: Option<String>,
    /// A pasta foi aberta à mão ("Abrir pasta") e está salva na config.
    pub manual: bool,
    pub sessions: Vec<SessionItem>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AccountTree {
    pub account: String,
    pub name: String,
    pub color: String,
    pub is_default: bool,
    pub projects: Vec<ProjectNode>,
}

// ---------- Abrir pasta (`pick_folder`, `open_folder`) ----------

/// Pasta escolhida no seletor nativo, já com a conta que as regras indicam.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PickedFolder {
    pub path: String,
    pub name: String,
    /// Conta sugerida pelas regras/override (o usuário ainda pode trocar).
    pub account: String,
    /// Por que essa conta: `override` | `rule:<prefixo>` | `default`.
    pub reason: String,
    /// Já está na lista de pastas abertas, ou alguma conta tem conversa nela (ou abaixo dela).
    pub known: bool,
}

// ---------- Copiar histórico entre contas (`plan_project_copy`, `apply_project_copy`) ----------

/// Resumo do que `relay_core::migrate` vai copiar (uma linha por `Action::describe()`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CopyPlanView {
    pub from: String,
    pub to: String,
    pub project: String,
    /// `sessionId`s que seriam copiados.
    pub sessions: Vec<String>,
    /// Descrição de cada ação (`Action::describe()`).
    pub actions: Vec<String>,
    pub files: usize,
    pub bytes: u64,
    /// Já existe conversa dessa pasta na conta de destino.
    pub already_there: bool,
}

/// Payload de `migrate-progress`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MigrateProgress {
    /// Identifica a operação (o mesmo valor enviado no comando).
    pub job: String,
    pub action: usize,
    pub total_actions: usize,
    pub label: String,
    pub files_done: usize,
    pub files_total: usize,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub done: bool,
}

impl MigrateProgress {
    /// 0–100 considerando bytes quando há (senão, ações).
    pub fn percent(&self) -> f64 {
        if self.done {
            return 100.0;
        }
        if self.bytes_total > 0 {
            return (self.bytes_done as f64 / self.bytes_total as f64 * 100.0).clamp(0.0, 100.0);
        }
        if self.total_actions > 0 {
            return (self.action as f64 / self.total_actions as f64 * 100.0).clamp(0.0, 100.0);
        }
        0.0
    }
}

// ---------- Sub-agentes (`list_subagents`) ----------

/// Um sub-agente (`Task`) gravado em `projects/<proj>/<sessionId>/subagents/`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SubagentInfo {
    pub agent_id: String,
    /// `tool_use_id` da chamada `Task` que criou o sub-agente (liga o card à transcrição).
    pub tool_use_id: String,
    pub agent_type: String,
    pub description: String,
    /// Caminho do `.jsonl` (argumento de `load_transcript`).
    pub path: String,
    pub finished: bool,
    pub messages: u32,
    pub size: u64,
}

impl SubagentInfo {
    /// "Explore · achar o parser" (ou só o que houver).
    pub fn label(&self) -> String {
        match (self.agent_type.as_str(), self.description.as_str()) {
            ("", "") => self.agent_id.clone(),
            ("", d) => d.to_string(),
            (t, "") => t.to_string(),
            (t, d) => format!("{t} · {d}"),
        }
    }
}

// ---------- Transcrição (`load_transcript`) ----------

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ToolResult {
    pub html: String,
    pub is_error: bool,
    pub truncated: bool,
}

/// Item renderizado. Os campos `html`/`input_html` já vêm sanitizados do backend.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Item {
    User {
        #[serde(default)]
        uuid: String,
        ts: Option<String>,
        html: String,
        #[serde(default)]
        images: u32,
    },
    Assistant {
        #[serde(default)]
        uuid: String,
        ts: Option<String>,
        model: Option<String>,
        html: String,
    },
    Thinking {
        #[serde(default)]
        uuid: String,
        ts: Option<String>,
        html: String,
    },
    Tool {
        id: String,
        ts: Option<String>,
        name: String,
        summary: String,
        input_html: String,
        result: Option<ToolResult>,
    },
    /// `level`: command | info | notice | warning | error | compact.
    System { ts: Option<String>, level: String, html: String },
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Transcript {
    pub session_id: Option<String>,
    pub cwd: Option<String>,
    pub items: Vec<Item>,
}

// ---------- Eventos ----------

/// Payload de `sessions-changed`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionsChanged {
    pub accounts: Vec<String>,
    /// `.jsonl` alterados. Vazio = não informado (considere tudo da conta como alterado).
    pub paths: Vec<String>,
}

impl SessionsChanged {
    /// O evento afeta este `.jsonl` (da conta `account`)?
    pub fn touches(&self, account: &str, path: &str) -> bool {
        let norm = |p: &str| p.replace('/', "\\").to_lowercase();
        self.accounts.iter().any(|a| a == account) && (self.paths.is_empty() || self.paths.iter().any(|p| norm(p) == norm(path)))
    }
}

/// Payload de `account-login-finished`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LoginFinished {
    pub id: String,
    pub ok: bool,
    pub error: Option<String>,
}

// ---------- Navegação (abas) ----------

/// Conversa existente aberta numa aba.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SessionRef {
    pub id: String,
    /// Caminho do `.jsonl`.
    pub path: String,
    pub title: String,
}

/// Destino de uma aba de chat: conta + projeto (pasta) + conversa (ou nova, se `None`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ChatTarget {
    pub account: String,
    pub project: String,
    pub session: Option<SessionRef>,
}

/// Compara dois caminhos de arquivo do jeito do Windows (`/` = `\`, sem diferenciar maiúsculas).
fn same_file(a: &str, b: &str) -> bool {
    !a.is_empty() && a.replace('/', "\\").eq_ignore_ascii_case(&b.replace('/', "\\"))
}

impl ChatTarget {
    /// Duas abas mostram a **mesma conversa**? Compara só conta + `session_id` (ou o caminho do
    /// `.jsonl`). O título fica **de fora de propósito**: ele muda quando o CLI gera o dele, e
    /// incluí-lo faria a mesma conversa abrir numa segunda aba. "Nova conversa" (`session: None`)
    /// nunca casa com nada, então sempre abre uma aba nova.
    pub fn same_session(&self, other: &Self) -> bool {
        let (Some(a), Some(b)) = (&self.session, &other.session) else { return false };
        self.account == other.account && ((!a.id.is_empty() && a.id == b.id) || same_file(&a.path, &b.path))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum TabKind {
    Chat(ChatTarget),
    Usage,
    Accounts,
    /// Transcrição somente leitura de um sub-agente (`Task`): caminho do `.jsonl` + rótulo.
    Subagent(SubagentRef),
}

/// Sub-agente aberto numa aba só de leitura.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SubagentRef {
    /// Caminho do `.jsonl` em `projects/<proj>/<sessionId>/subagents/`.
    pub path: String,
    /// Rótulo da aba ("Explore · descrição…").
    pub label: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tab {
    pub id: u32,
    pub kind: TabKind,
}
