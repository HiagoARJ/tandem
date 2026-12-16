//! Decisões de permissão (`can_use_tool`) e a tabela de pedidos pendentes.
//!
//! O CLI manda `control_request{subtype:"can_use_tool"}` e espera um `control_response`
//! com `{behavior:"allow", updatedInput, updatedPermissions?}` ou `{behavior:"deny", message, interrupt?}`.
//! AskUserQuestion e ExitPlanMode usam o mesmo caminho: a resposta do usuário vai em `updatedInput`
//! (igual à extensão do VS Code 2.1.319).

use super::protocol::{PermissionMode, PermissionRequest};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::sync::Mutex;

/// Mensagem que a extensão do VS Code usa ao negar sem motivo ("pare e espere").
pub const DENY_STOP_MESSAGE: &str = "The user doesn't want to proceed with this tool use. The tool use was rejected (eg. if it was a file edit, the new_string was NOT written to the file). STOP what you are doing and wait for the user to tell you how to proceed.";
/// Prefixo usado pela extensão ao negar com um motivo digitado pelo usuário.
pub const DENY_REASON_PREFIX: &str = "The user doesn't want to proceed with this tool use. The tool use was rejected (eg. if it was a file edit, the new_string was NOT written to the file). The user provided the following reason for the rejection: ";
/// Mensagem da extensão para "continuar planejando" no ExitPlanMode.
pub const KEEP_PLANNING_MESSAGE: &str = "User chose to stay in plan mode and continue planning";

/// O que o usuário decidiu sobre um pedido de permissão.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "behavior", rename_all = "camelCase")]
pub enum PermissionDecision {
    Allow {
        /// Entrada (possivelmente editada) da ferramenta. `None` = usar a entrada original do pedido.
        #[serde(default, rename = "updatedInput")]
        updated_input: Option<Value>,
        /// Regras a gravar (ex.: as `permission_suggestions` para "sempre permitir").
        #[serde(default, rename = "updatedPermissions")]
        updated_permissions: Vec<Value>,
    },
    Deny {
        message: String,
        /// `true` interrompe o turno inteiro (o modelo para e espera o usuário).
        #[serde(default)]
        interrupt: bool,
    },
}

impl PermissionDecision {
    /// Permitir uma vez, com a entrada original.
    pub fn allow() -> Self {
        Self::Allow { updated_input: None, updated_permissions: vec![] }
    }

    /// Permitir com a entrada alterada pelo usuário.
    pub fn allow_with_input(input: Value) -> Self {
        Self::Allow { updated_input: Some(input), updated_permissions: vec![] }
    }

    /// "Sempre permitir": aplica as sugestões que vieram no pedido (`permission_suggestions`).
    /// Use [`with_destination`] para escolher onde gravar (sessão, projeto local, usuário).
    pub fn allow_always(suggestions: Vec<Value>) -> Self {
        Self::Allow { updated_input: None, updated_permissions: suggestions }
    }

    /// Negar com um motivo: o modelo recebe o motivo e pode continuar o turno.
    pub fn deny(reason: &str) -> Self {
        let message = if reason.trim().is_empty() { DENY_STOP_MESSAGE.to_string() } else { format!("{DENY_REASON_PREFIX}{reason}") };
        Self::Deny { message, interrupt: reason.trim().is_empty() }
    }

    /// Negar e parar o turno (comportamento do botão "Não" sem motivo na extensão).
    pub fn deny_and_stop() -> Self {
        Self::Deny { message: DENY_STOP_MESSAGE.to_string(), interrupt: true }
    }

    /// Negar com mensagem exata (sem o prefixo padrão).
    pub fn deny_raw(message: &str, interrupt: bool) -> Self {
        Self::Deny { message: message.to_string(), interrupt }
    }

    /// Resposta do AskUserQuestion. `answers` mapeia o texto da pergunta para a resposta.
    /// Em multiSelect, junte os rótulos com ", " (ex.: `"A, B"`); em "Outro", mande o texto digitado.
    pub fn answer_questions<I, K, V>(original_input: &Value, answers: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        let mut input = original_input.as_object().cloned().unwrap_or_default();
        let map: Map<String, Value> = answers.into_iter().map(|(k, v)| (k.into(), Value::String(v.into()))).collect();
        input.insert("answers".into(), Value::Object(map));
        Self::allow_with_input(Value::Object(input))
    }

    /// Aprovar o plano (ExitPlanMode) e trocar o modo da sessão para `next_mode`
    /// (`AcceptEdits` = "sim, aceitar edições automaticamente"; `Default` = "sim, aprovar manualmente").
    /// O modo vai como regra `setMode` em `updatedPermissions`, como a extensão faz.
    pub fn approve_plan(next_mode: PermissionMode) -> Self {
        Self::Allow {
            updated_input: None,
            updated_permissions: vec![json!({ "type": "setMode", "mode": next_mode.as_str(), "destination": "session" })],
        }
    }

    /// Recusar o plano e continuar planejando, opcionalmente com um comentário para o modelo.
    pub fn keep_planning(feedback: Option<&str>) -> Self {
        match feedback.map(str::trim).filter(|f| !f.is_empty()) {
            Some(f) => Self::Deny { message: format!("{DENY_REASON_PREFIX}{f}"), interrupt: false },
            None => Self::Deny { message: KEEP_PLANNING_MESSAGE.to_string(), interrupt: true },
        }
    }

    /// Troca o `destination` das regras (exceto `setMode`, que fica como veio).
    /// Destinos válidos: `session`, `localSettings`, `projectSettings`, `userSettings`.
    pub fn with_destination(mut self, destination: &str) -> Self {
        if let Self::Allow { updated_permissions, .. } = &mut self {
            for p in updated_permissions.iter_mut() {
                if p.get("type").and_then(Value::as_str) != Some("setMode") {
                    if let Some(o) = p.as_object_mut() {
                        o.insert("destination".into(), Value::String(destination.into()));
                    }
                }
            }
        }
        self
    }

    /// Corpo do `control_response` para o pedido `req`.
    pub fn to_response(&self, req: &PermissionRequest) -> Value {
        match self {
            Self::Allow { updated_input, updated_permissions } => {
                let mut o = Map::new();
                o.insert("behavior".into(), "allow".into());
                // O CLI exige `updatedInput`: sem edição, devolvemos a entrada original.
                o.insert("updatedInput".into(), updated_input.clone().unwrap_or_else(|| req.input.clone()));
                if !updated_permissions.is_empty() {
                    o.insert("updatedPermissions".into(), Value::Array(updated_permissions.clone()));
                }
                if !req.tool_use_id.is_empty() {
                    o.insert("toolUseID".into(), req.tool_use_id.clone().into());
                }
                Value::Object(o)
            }
            Self::Deny { message, interrupt } => {
                let mut o = Map::new();
                o.insert("behavior".into(), "deny".into());
                o.insert("message".into(), message.clone().into());
                if *interrupt {
                    o.insert("interrupt".into(), true.into());
                }
                if !req.tool_use_id.is_empty() {
                    o.insert("toolUseID".into(), req.tool_use_id.clone().into());
                }
                Value::Object(o)
            }
        }
    }
}

/// Pedidos `can_use_tool` ainda sem resposta, por `request_id`.
#[derive(Debug, Default)]
pub struct PendingPermissions {
    map: Mutex<HashMap<String, PermissionRequest>>,
}

impl PendingPermissions {
    pub fn insert(&self, req: PermissionRequest) {
        self.map.lock().unwrap().insert(req.request_id.clone(), req);
    }

    /// Remove e devolve o pedido (para responder ou porque o CLI cancelou).
    pub fn take(&self, request_id: &str) -> Option<PermissionRequest> {
        self.map.lock().unwrap().remove(request_id)
    }

    pub fn get(&self, request_id: &str) -> Option<PermissionRequest> {
        self.map.lock().unwrap().get(request_id).cloned()
    }

    pub fn list(&self) -> Vec<PermissionRequest> {
        self.map.lock().unwrap().values().cloned().collect()
    }

    pub fn clear(&self) -> Vec<PermissionRequest> {
        self.map.lock().unwrap().drain().map(|(_, v)| v).collect()
    }

    pub fn len(&self) -> usize {
        self.map.lock().unwrap().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req() -> PermissionRequest {
        PermissionRequest::from_request(
            "r1",
            &json!({"subtype":"can_use_tool","tool_name":"Write","input":{"file_path":"a.txt","content":"x"},"tool_use_id":"toolu_1",
                   "permission_suggestions":[{"type":"addRules","rules":[{"toolName":"Write"}],"behavior":"allow","destination":"session"}]}),
        )
    }

    #[test]
    fn allow_uses_original_input() {
        let r = req();
        let v = PermissionDecision::allow().to_response(&r);
        assert_eq!(v["behavior"], "allow");
        assert_eq!(v["updatedInput"]["file_path"], "a.txt");
        assert_eq!(v["toolUseID"], "toolu_1");
        assert!(v.get("updatedPermissions").is_none());
    }

    #[test]
    fn allow_always_and_destination() {
        let r = req();
        let d = PermissionDecision::allow_always(r.permission_suggestions.clone()).with_destination("localSettings");
        let v = d.to_response(&r);
        assert_eq!(v["updatedPermissions"][0]["destination"], "localSettings");
        let p = PermissionDecision::approve_plan(PermissionMode::AcceptEdits).with_destination("localSettings");
        assert_eq!(p.to_response(&r)["updatedPermissions"][0]["destination"], "session");
    }

    #[test]
    fn deny_variants() {
        let r = req();
        let v = PermissionDecision::deny("não").to_response(&r);
        assert_eq!(v["behavior"], "deny");
        assert!(v["message"].as_str().unwrap().ends_with("não"));
        assert!(v.get("interrupt").is_none());
        let v = PermissionDecision::deny_and_stop().to_response(&r);
        assert_eq!(v["interrupt"], true);
        let v = PermissionDecision::keep_planning(None).to_response(&r);
        assert_eq!(v["message"], KEEP_PLANNING_MESSAGE);
    }

    #[test]
    fn answers() {
        let input = json!({"questions":[{"question":"Cor?","header":"Cor","options":[],"multiSelect":false}]});
        let d = PermissionDecision::answer_questions(&input, [("Cor?", "Azul")]);
        let v = d.to_response(&req());
        assert_eq!(v["updatedInput"]["answers"]["Cor?"], "Azul");
        assert!(v["updatedInput"]["questions"].is_array());
    }

    #[test]
    fn pending_table() {
        let p = PendingPermissions::default();
        p.insert(req());
        assert_eq!(p.len(), 1);
        assert!(p.take("r1").is_some());
        assert!(p.take("r1").is_none());
    }
}
