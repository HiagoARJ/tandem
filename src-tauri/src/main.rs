//! Relay (app gráfico): Tauri 2 + interface React (`ui/`). O backend usa o `relay-core`.
//!
//! - Estado gerenciado: `Mutex<Config>` e `Mutex<Store>` (ver `state.rs`), mais o que cada
//!   módulo de comandos registrar no próprio `setup`.
//! - Comandos: `commands::handlers()` junta os grupos de `commands/*.rs`.

// Sem janela de console no executável final (release).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod error;
mod git;
mod projects;
mod render;
mod state;
mod transcript;
mod watcher;

use relay_core::config::Config;
use relay_core::store::Store;
use std::sync::Mutex;

fn main() {
    // Config inválida: não seguimos com a padrão, porque um `save` posterior apagaria a do usuário.
    let cfg = match Config::load_or_default() {
        Ok(c) => c,
        Err(e) => fatal(&format!("Não foi possível ler a configuração:\n{e:#}")),
    };
    let store = match Store::open_default() {
        Ok(s) => s,
        Err(e) => fatal(&format!("Não foi possível abrir o banco do app:\n{e:#}")),
    };

    let result = tauri::Builder::default()
        // Notificações do Windows (alertas de limite e avisos do chat; ver `commands/metrics.rs`).
        .plugin(tauri_plugin_notification::init())
        // Diálogos nativos: escolher o `claude.exe` na primeira execução (`commands/setup.rs`)
        // e a pasta do botão "Abrir pasta" da sidebar.
        .plugin(tauri_plugin_dialog::init())
        .manage(Mutex::new(cfg))
        .manage(Mutex::new(store))
        .setup(|app| {
            commands::setup(app)?;
            Ok(())
        })
        .invoke_handler(commands::handlers())
        .run(tauri::generate_context!());
    if let Err(e) = result {
        fatal(&format!("Erro ao iniciar o Relay:\n{e}"));
    }
}

/// Mostra o erro (caixa de mensagem no Windows, já que o app não tem console) e sai.
fn fatal(msg: &str) -> ! {
    eprintln!("{msg}");
    #[cfg(windows)]
    {
        // `msg * ...` não existe em todas as edições; usamos PowerShell só para exibir o aviso.
        let script = format!(
            "Add-Type -AssemblyName PresentationFramework; [System.Windows.MessageBox]::Show('{}', 'Relay') | Out-Null",
            msg.replace('\'', "''")
        );
        let _ = std::process::Command::new("powershell").args(["-NoProfile", "-Command", &script]).status();
    }
    std::process::exit(1);
}
