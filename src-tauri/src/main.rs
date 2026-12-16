//! Tandem (app gráfico): Tauri 2 + interface React (`ui/`). O backend usa o `tandem-core`.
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

use std::sync::Mutex;
use tandem_core::config::Config;
use tandem_core::store::Store;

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
    // Antes de a janela existir: o WebView2 cria a pasta dele ao abrir.
    inherit_webview_storage();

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
        fatal(&format!("Erro ao iniciar o Tandem:\n{e}"));
    }
}

/// Identificador do app quando ele se chamava Relay (a pasta do WebView2 leva esse nome).
const LEGACY_IDENTIFIER: &str = "com.relay.desktop";
const IDENTIFIER: &str = "com.tandem.desktop";

/// Primeira execução depois da troca de nome (Relay -> Tandem): traz o `localStorage` do app
/// antigo, onde ficam as abas lembradas, os grupos do painel de git e as larguras dos painéis.
///
/// O identificador mudou, e com ele a pasta do WebView2 (`%LOCALAPPDATA%\<identificador>`). Só o
/// `Local Storage` é copiado: o resto da pasta é cache, que o WebView2 refaz. As chaves ainda
/// chegam com o prefixo `relay.`; quem as renomeia é o script inicial do `ui/index.html`.
/// Tudo aqui é conveniência: qualquer falha vira aviso e o app abre com as preferências padrão.
fn inherit_webview_storage() {
    // Pasta de dados trocada à mão (testes): não há o que herdar.
    if std::env::var_os("WEBVIEW2_USER_DATA_FOLDER").is_some() {
        return;
    }
    let Some(base) = std::env::var_os("LOCALAPPDATA").map(std::path::PathBuf::from) else { return };
    if let Err(e) = copy_local_storage(&base.join(LEGACY_IDENTIFIER), &base.join(IDENTIFIER)) {
        eprintln!("aviso: não deu para herdar as preferências do Relay: {e}");
    }
}

/// Copia `EBWebView\Default\Local Storage` de `old` para `new`, se `new` ainda não existe.
fn copy_local_storage(old: &std::path::Path, new: &std::path::Path) -> std::io::Result<()> {
    let rel = std::path::Path::new("EBWebView").join("Default").join("Local Storage").join("leveldb");
    let (from, to) = (old.join(&rel), new.join(&rel));
    if new.exists() || !from.is_dir() {
        return Ok(());
    }
    std::fs::create_dir_all(&to)?;
    for e in std::fs::read_dir(&from)?.flatten() {
        // `LOCK` é a trava do banco: fica presa se o app antigo estiver aberto, e o novo cria a dele.
        if e.file_type().is_ok_and(|t| t.is_file()) && e.file_name() != "LOCK" {
            std::fs::copy(e.path(), to.join(e.file_name()))?;
        }
    }
    Ok(())
}

/// Mostra o erro (caixa de mensagem no Windows, já que o app não tem console) e sai.
fn fatal(msg: &str) -> ! {
    eprintln!("{msg}");
    #[cfg(windows)]
    {
        // `msg * ...` não existe em todas as edições; usamos PowerShell só para exibir o aviso.
        let script = format!(
            "Add-Type -AssemblyName PresentationFramework; [System.Windows.MessageBox]::Show('{}', 'Tandem') | Out-Null",
            msg.replace('\'', "''")
        );
        let _ = std::process::Command::new("powershell").args(["-NoProfile", "-Command", &script]).status();
    }
    std::process::exit(1);
}

#[cfg(test)]
mod tests {
    use super::copy_local_storage;

    #[test]
    fn copies_local_storage_once_and_skips_the_lock() {
        let tmp = tempfile::tempdir().unwrap();
        let (old, new) = (tmp.path().join("com.relay.desktop"), tmp.path().join("com.tandem.desktop"));
        let rel = std::path::Path::new("EBWebView").join("Default").join("Local Storage").join("leveldb");
        std::fs::create_dir_all(old.join(&rel)).unwrap();
        std::fs::write(old.join(&rel).join("000003.log"), "dados").unwrap();
        std::fs::write(old.join(&rel).join("LOCK"), "").unwrap();
        // Cache do WebView2: não vem junto.
        std::fs::create_dir_all(old.join("EBWebView").join("GrShaderCache")).unwrap();

        copy_local_storage(&old, &new).unwrap();
        assert_eq!(std::fs::read_to_string(new.join(&rel).join("000003.log")).unwrap(), "dados");
        assert!(!new.join(&rel).join("LOCK").exists() && !new.join("EBWebView").join("GrShaderCache").exists());

        // A pasta nova já existe: o que o usuário fez no Tandem não é sobrescrito.
        std::fs::write(new.join(&rel).join("000003.log"), "do tandem").unwrap();
        copy_local_storage(&old, &new).unwrap();
        assert_eq!(std::fs::read_to_string(new.join(&rel).join("000003.log")).unwrap(), "do tandem");

        // Sem app antigo instalado, não cria nada.
        let vazio = tempfile::tempdir().unwrap();
        copy_local_storage(&vazio.path().join("a"), &vazio.path().join("b")).unwrap();
        assert!(!vazio.path().join("b").exists());
    }
}
