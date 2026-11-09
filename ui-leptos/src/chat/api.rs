//! Comandos `chat_*` do backend e o roteamento do evento `chat-event` para a aba certa.
//!
//! O Tauri entrega `chat-event` a um único ouvinte global (registrado uma vez); cada
//! `ChatView` se inscreve com o seu `tab_id` em [`subscribe`] e sai em [`unsubscribe`]
//! quando a aba fecha (assim nenhum callback fica apontando para sinais já descartados).

use super::types::*;
use crate::api::{invoke, listen};
use crate::types::{Item, Transcript};
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

pub const CHAT_EVENT: &str = "chat-event";

type Route = Rc<dyn Fn(ChatEvent)>;

thread_local! {
    static ROUTES: RefCell<HashMap<String, Route>> = RefCell::new(HashMap::new());
    static LISTENING: Cell<bool> = const { Cell::new(false) };
}

/// Passa a receber os eventos da aba `tab_id`.
pub fn subscribe(tab_id: &str, f: impl Fn(ChatEvent) + 'static) {
    if !LISTENING.with(|l| l.replace(true)) {
        listen::<ChatEventMsg>(CHAT_EVENT, |m| {
            // Clona o callback antes de chamar: ele pode se desinscrever durante a chamada.
            let route = ROUTES.with(|r| r.borrow().get(&m.tab_id).cloned());
            if let Some(f) = route {
                f(m.event);
            }
        });
    }
    ROUTES.with(|r| r.borrow_mut().insert(tab_id.to_string(), Rc::new(f)));
}

pub fn unsubscribe(tab_id: &str) {
    ROUTES.with(|r| r.borrow_mut().remove(tab_id));
}

#[allow(clippy::too_many_arguments)]
pub async fn start(
    tab_id: &str,
    account: &str,
    cwd: &str,
    resume: Option<&str>,
    model: Option<&str>,
    permission_mode: Option<&str>,
    effort: Option<&str>,
    title: Option<&str>,
) -> Result<StartInfo, String> {
    invoke(
        "chat_start",
        json!({
            "tab_id": tab_id, "account": account, "cwd": cwd, "resume": resume, "model": model,
            "permission_mode": permission_mode, "effort": effort, "title": title,
        }),
    )
    .await
}

pub async fn send(tab_id: &str, text: &str, images: &[ImageAtt]) -> Result<Item, String> {
    invoke("chat_send", json!({ "tab_id": tab_id, "text": text, "images": images })).await
}

/// `decision`: `{"type": "allow" | "allow_always" | "deny" | "answers" | "approve_plan" | "keep_planning", ...}`.
pub async fn permission(tab_id: &str, request_id: &str, decision: Value) -> Result<(), String> {
    invoke("chat_permission", json!({ "tab_id": tab_id, "request_id": request_id, "decision": decision })).await
}

pub async fn interrupt(tab_id: &str) -> Result<(), String> {
    invoke("chat_interrupt", json!({ "tab_id": tab_id })).await
}

pub async fn set_mode(tab_id: &str, mode: &str) -> Result<(), String> {
    invoke("chat_set_mode", json!({ "tab_id": tab_id, "mode": mode })).await
}

pub async fn set_model(tab_id: &str, model: Option<&str>) -> Result<(), String> {
    invoke("chat_set_model", json!({ "tab_id": tab_id, "model": model })).await
}

pub async fn set_effort(tab_id: &str, effort: Option<&str>) -> Result<(), String> {
    invoke("chat_set_effort", json!({ "tab_id": tab_id, "effort": effort })).await
}

pub async fn close(tab_id: &str) -> Result<(), String> {
    invoke("chat_close", json!({ "tab_id": tab_id })).await
}

pub async fn commands(tab_id: &str, account: &str, cwd: &str) -> Result<Vec<CommandView>, String> {
    invoke("chat_commands", json!({ "tab_id": tab_id, "account": account, "cwd": cwd })).await
}

pub async fn models(tab_id: &str, account: &str, cwd: &str) -> Result<Vec<ModelView>, String> {
    invoke("chat_models", json!({ "tab_id": tab_id, "account": account, "cwd": cwd })).await
}

pub async fn bypass_allowed(account: &str) -> Result<bool, String> {
    invoke("chat_bypass_allowed", json!({ "account": account })).await
}

pub async fn list_files(cwd: &str, query: &str) -> Result<Vec<FileHit>, String> {
    invoke("list_files", json!({ "cwd": cwd, "query": query, "limit": 30 })).await
}

pub async fn history(path: &str) -> Result<Transcript, String> {
    invoke("chat_history", json!({ "path": path })).await
}
