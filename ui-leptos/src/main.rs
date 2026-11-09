//! Interface do Relay (Leptos 0.7, CSR). Compilada para WASM pelo Trunk e servida pelo Tauri.
//!
//! Módulos:
//! - `app`: layout, abas e estado global (`AppCtx`).
//! - `api`: ponte com o Tauri (`invoke`/`listen`) e wrappers tipados dos comandos.
//! - `types`: tipos do JSON dos comandos e da navegação.
//! - `sidebar`, `status_bar`, `accounts_page`: telas da Fase 2.
//! - `setup`: faixa de primeira execução (achar o `claude.exe`, avisar que falta login).
//! - `chat` e `dashboard`: stubs a serem preenchidos nas próximas fases.

mod accounts_page;
mod api;
mod app;
mod chat;
mod dashboard;
mod setup;
mod sidebar;
mod status_bar;
mod types;
mod util;

fn main() {
    console_error_panic_hook::set_once();
    leptos::mount::mount_to_body(app::App);
}
