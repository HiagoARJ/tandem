//! Ponte com o Tauri (`withGlobalTauri: true`): `window.__TAURI__.core.invoke` e
//! `window.__TAURI__.event.listen`, mais wrappers tipados de cada comando.
//!
//! - [`invoke`]: chamada genérica. Argumentos são um objeto serializável com chaves em
//!   **snake_case** (os comandos usam `rename_all = "snake_case"`). Erro = mensagem (String).
//! - [`listen`]: registra um ouvinte de evento para a vida toda do app.
//! - Para comandos novos (chat, métricas), use `invoke` direto ou crie um wrapper aqui.

use crate::types::*;
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Value};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "core"], js_name = invoke, catch)]
    async fn tauri_invoke(cmd: &str, args: JsValue) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "event"], js_name = listen, catch)]
    async fn tauri_listen(event: &str, handler: &Closure<dyn FnMut(JsValue)>) -> Result<JsValue, JsValue>;
}

/// Rodando dentro do Tauri? (Fora dele, ex. `trunk serve` no navegador, os comandos falham.)
pub fn is_tauri() -> bool {
    web_sys::window()
        .and_then(|w| js_sys::Reflect::get(&w, &"__TAURI__".into()).ok())
        .is_some_and(|v| !v.is_undefined() && !v.is_null())
}

fn js_err(e: JsValue) -> String {
    e.as_string()
        .or_else(|| js_sys::JSON::stringify(&e).ok().and_then(|s| s.as_string()))
        .unwrap_or_else(|| "erro desconhecido".into())
}

/// Chama um comando Tauri. `args`: objeto (ex.: `json!({"id": "trabalho"})`) ou struct `Serialize`.
pub async fn invoke<T: DeserializeOwned>(cmd: &str, args: impl Serialize) -> Result<T, String> {
    if !is_tauri() {
        return Err("fora do app Tauri: comandos indisponíveis".into());
    }
    let ser = serde_wasm_bindgen::Serializer::json_compatible();
    let args = args.serialize(&ser).map_err(|e| e.to_string())?;
    let out = tauri_invoke(cmd, args).await.map_err(js_err)?;
    serde_wasm_bindgen::from_value(out).map_err(|e| format!("resposta inesperada de {cmd}: {e}"))
}

/// Ouve um evento do backend durante toda a vida do app. `f` recebe o `payload` já tipado.
pub fn listen<T: DeserializeOwned + 'static>(event: &str, f: impl Fn(T) + 'static) {
    if !is_tauri() {
        return;
    }
    let name = event.to_string();
    let cb = Closure::<dyn FnMut(JsValue)>::new(move |ev: JsValue| {
        let payload = js_sys::Reflect::get(&ev, &"payload".into()).unwrap_or(JsValue::NULL);
        match serde_wasm_bindgen::from_value::<T>(payload) {
            Ok(p) => f(p),
            Err(e) => web_sys::console::warn_1(&format!("evento {name}: payload inesperado: {e}").into()),
        }
    });
    let event = event.to_string();
    leptos::task::spawn_local(async move {
        if let Err(e) = tauri_listen(&event, &cb).await {
            web_sys::console::error_1(&format!("listen {event}: {}", js_err(e)).into());
        }
        // O ouvinte vale até o app fechar.
        cb.forget();
    });
}

/// Nomes dos eventos emitidos pelo backend.
pub mod events {
    /// Payload [`crate::types::SessionsChanged`].
    pub const SESSIONS_CHANGED: &str = "sessions-changed";
    /// Payload `null`.
    pub const CONFIG_CHANGED: &str = "config-changed";
    /// Payload [`crate::types::LoginFinished`].
    pub const LOGIN_FINISHED: &str = "account-login-finished";
    /// Andamento de uma cópia entre contas. Payload [`crate::types::MigrateProgress`].
    pub const MIGRATE_PROGRESS: &str = "migrate-progress";
}

// ---------- Contas ----------

pub async fn list_accounts() -> Result<Vec<AccountView>, String> {
    invoke("list_accounts", json!({})).await
}

pub async fn get_config() -> Result<ConfigView, String> {
    invoke("get_config", json!({})).await
}

pub async fn add_account(
    id: &str,
    name: Option<&str>,
    color: Option<&str>,
    prefixes: &[String],
    dir: Option<&str>,
    copy_shared: bool,
    install_plugins: bool,
) -> Result<AddAccountResult, String> {
    invoke(
        "add_account",
        json!({"id": id, "name": name, "color": color, "prefixes": prefixes, "dir": dir, "copy_shared": copy_shared, "install_plugins": install_plugins}),
    )
    .await
}

/// Campos `None` não mudam. `prefixes: Some(..)` substitui as regras da conta.
pub async fn update_account(
    id: &str,
    name: Option<&str>,
    color: Option<&str>,
    default_model: Option<&str>,
    prefixes: Option<&[String]>,
) -> Result<AccountView, String> {
    invoke(
        "update_account",
        json!({"id": id, "name": name, "color": color, "default_model": default_model, "prefixes": prefixes}),
    )
    .await
}

pub async fn remove_account(id: &str) -> Result<(), String> {
    invoke("remove_account", json!({"id": id})).await
}

pub async fn set_default_account(id: &str) -> Result<(), String> {
    invoke("set_default_account", json!({"id": id})).await
}

pub async fn add_rule(prefix: &str, account: &str) -> Result<(), String> {
    invoke("add_rule", json!({"prefix": prefix, "account": account})).await
}

pub async fn remove_rule(prefix: &str) -> Result<(), String> {
    invoke("remove_rule", json!({"prefix": prefix})).await
}

/// `account: None` remove o override do projeto.
pub async fn set_override(project: &str, account: Option<&str>) -> Result<(), String> {
    invoke("set_override", json!({"project": project, "account": account})).await
}

/// Retorna logo; o resultado chega no evento `account-login-finished`.
pub async fn login_account(id: &str) -> Result<(), String> {
    invoke("login_account", json!({"id": id})).await
}

pub async fn auth_status(id: &str) -> Result<Value, String> {
    invoke("auth_status", json!({"id": id})).await
}

// ---------- Conversas ----------

pub async fn list_projects(account: Option<&str>) -> Result<Vec<AccountTree>, String> {
    invoke("list_projects", json!({"account": account})).await
}

pub async fn load_transcript(path: &str) -> Result<Transcript, String> {
    invoke("load_transcript", json!({"path": path})).await
}

pub async fn rename_session(account: &str, session: &str, title: Option<&str>) -> Result<(), String> {
    invoke("rename_session", json!({"account": account, "session": session, "title": title})).await
}

pub async fn pin_session(account: &str, session: &str, pinned: bool) -> Result<(), String> {
    invoke("pin_session", json!({"account": account, "session": session, "pinned": pinned})).await
}

pub async fn archive_session(account: &str, session: &str, archived: bool) -> Result<(), String> {
    invoke("archive_session", json!({"account": account, "session": session, "archived": archived})).await
}

pub async fn syntax_css() -> Result<String, String> {
    invoke("syntax_css", json!({})).await
}

pub async fn open_url(url: &str) -> Result<(), String> {
    invoke("open_url", json!({"url": url})).await
}

pub async fn reveal_path(path: &str) -> Result<(), String> {
    invoke("reveal_path", json!({"path": path})).await
}

/// Sub-agentes (`Task`) gravados ao lado da conversa.
pub async fn list_subagents(session_path: &str) -> Result<Vec<SubagentInfo>, String> {
    invoke("list_subagents", json!({"session_path": session_path})).await
}

// ---------- Abrir pasta ----------

/// Abre o seletor nativo de pasta. `None` = o usuário cancelou.
pub async fn pick_folder(start_in: Option<&str>) -> Result<Option<PickedFolder>, String> {
    invoke("pick_folder", json!({"start_in": start_in})).await
}

/// Salva a pasta na config (e o override, se `account` não for a conta sugerida).
pub async fn open_folder(path: &str, account: Option<&str>) -> Result<PickedFolder, String> {
    invoke("open_folder", json!({"path": path, "account": account})).await
}

pub async fn forget_folder(path: &str) -> Result<(), String> {
    invoke("forget_folder", json!({"path": path})).await
}

// ---------- Copiar histórico entre contas ----------

/// Prévia da cópia (não escreve nada).
pub async fn plan_project_copy(project: &str, from: &str, to: &str) -> Result<CopyPlanView, String> {
    invoke("plan_project_copy", json!({"project": project, "from": from, "to": to})).await
}

/// Executa a cópia. O andamento chega em `migrate-progress` com o mesmo `job`.
pub async fn apply_project_copy(job: &str, project: &str, from: &str, to: &str) -> Result<Vec<String>, String> {
    invoke("apply_project_copy", json!({"job": job, "project": project, "from": from, "to": to})).await
}
