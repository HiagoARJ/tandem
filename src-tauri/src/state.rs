//! Estado gerenciado pelo Tauri e utilitários para acessá-lo.
//!
//! - `Mutex<Config>`: configuração atual (`config.toml`). Toda mudança passa por [`mutate_config`],
//!   que salva no disco, emite `config-changed` e reconfigura o watcher.
//! - `Mutex<Store>`: SQLite do app (cache de metadados, `session_ui`, métricas).
//!
//! Nos comandos: `cfg: State<'_, Mutex<Config>>` / `store: State<'_, Mutex<Store>>`.
//! Fora deles (threads, `spawn_blocking`): [`config`] e [`with_store`] a partir de um `AppHandle`.

use anyhow::Result;
use std::sync::{Mutex, MutexGuard};
use tandem_core::config::Config;
use tandem_core::store::Store;
use tauri::{AppHandle, Emitter, Manager, Runtime};

/// Eventos emitidos pelo backend (nome usado no `listen` do JS).
pub mod events {
    /// Arquivos em `<conta>/projects` mudaram. Payload: `{ "accounts": ["pessoal", ...] }`.
    pub const SESSIONS_CHANGED: &str = "sessions-changed";
    /// A configuração mudou (conta/regra/override). Payload: `null`.
    pub const CONFIG_CHANGED: &str = "config-changed";
    /// Fim do login de uma conta. Payload: `{ "id": "...", "ok": bool, "error": string|null }`.
    pub const LOGIN_FINISHED: &str = "account-login-finished";
    /// Andamento de uma cópia entre contas (ou da preparação de uma conta nova).
    /// Payload: [`crate::commands::sessions::MigrateProgress`].
    pub const MIGRATE_PROGRESS: &str = "migrate-progress";
}

/// Roda trabalho bloqueante (disco, SQLite, processos) fora da thread principal.
/// Uso nos comandos `async`: `blocking(move || { ... }).await`.
pub async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> crate::error::CmdResult<T> {
    match tauri::async_runtime::spawn_blocking(f).await {
        Ok(r) => r.map_err(Into::into),
        Err(e) => Err(crate::error::fail(format!("tarefa interrompida: {e}"))),
    }
}

/// Trava um mutex mesmo que outra thread tenha entrado em pânico com ele travado.
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Cópia da configuração atual.
pub fn config<R: Runtime>(app: &AppHandle<R>) -> Config {
    lock(&app.state::<Mutex<Config>>()).clone()
}

/// Executa `f` com o `Store` travado.
pub fn with_store<R: Runtime, T>(app: &AppHandle<R>, f: impl FnOnce(&Store) -> Result<T>) -> Result<T> {
    let st = app.state::<Mutex<Store>>();
    let g = lock(&st);
    f(&g)
}

/// Aplica uma mudança na configuração: valida (via `save`), grava, avisa a UI e refaz o watcher.
/// Se o `save` falhar, a configuração em memória não muda.
pub fn mutate_config<R: Runtime, T>(app: &AppHandle<R>, f: impl FnOnce(&mut Config) -> Result<T>) -> Result<T> {
    let out = {
        let st = app.state::<Mutex<Config>>();
        let mut guard = lock(&st);
        let mut next = guard.clone();
        let out = f(&mut next)?;
        next.save()?;
        *guard = next;
        out
    };
    let _ = app.emit(events::CONFIG_CHANGED, ());
    crate::watcher::rewatch(app);
    Ok(out)
}
