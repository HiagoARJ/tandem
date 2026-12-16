//! Comandos da **primeira execução** (tela de `ui/src/setup.rs`).
//!
//! O app não embute o Claude Code: ele inicia o `claude.exe` oficial. Quando o executável não
//! está no PATH nem em `~/.local/bin`, o `get_config` (em `accounts.rs`) devolve
//! `claude_exe_error` e a UI mostra a faixa de configuração. Daqui saem os dois comandos dela:
//!
//! - [`check_claude_path`]: valida um caminho **sem** gravar nada (usado logo depois do seletor
//!   de arquivo, para mostrar a versão antes de confirmar);
//! - [`set_claude_path`]: valida e grava em `claude_path` no `config.toml`.
//!
//! Validar aqui (e não só no front) é o que garante que o caminho escolhido é mesmo um CLI que
//! responde: rodamos `<exe> --version` e exigimos saída com "Claude Code".

use crate::error::{fail, CmdResult};
use crate::state;
use anyhow::{bail, Context, Result};
use serde::Serialize;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;
use tandem_core::accounts;
use tandem_core::config::Config;
use tauri::{AppHandle, Runtime};

/// Sem janela de console ao rodar `claude --version` (o app é `windows_subsystem = "windows"`,
/// mas um `Command` filho abriria um console piscando na tela).
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// `claude --version` demora pouco; acima disso provavelmente o executável não é o CLI.
const VERSION_TIMEOUT: Duration = Duration::from_secs(20);

/// Resultado da validação de um `claude.exe`.
#[derive(Debug, Clone, Serialize)]
pub struct ClaudeCheck {
    /// Caminho realmente usado (já expandido; `~` resolvido).
    pub path: String,
    /// Primeira linha de `claude --version`, ex.: `2.1.310 (Claude Code)`.
    pub version: String,
    /// `true` quando o caminho veio da detecção automática (PATH / `~/.local/bin`),
    /// ou seja, o usuário não precisa gravar nada.
    pub auto: bool,
}

/// Roda `<exe> --version` e devolve a primeira linha da saída.
///
/// Erro quando o processo não inicia, demora demais, sai com código != 0 ou a saída não parece
/// a do Claude Code (evita salvar, por engano, o caminho de outro programa qualquer).
fn probe_version(exe: &PathBuf) -> Result<String> {
    let mut cmd = Command::new(exe);
    cmd.arg("--version");
    // O CLI lê `CLAUDE_CONFIG_DIR` do ambiente; `--version` não toca em nada, mas limpamos
    // mesmo assim para que a checagem não dependa da conta.
    cmd.env_remove("CLAUDE_CONFIG_DIR");
    cmd.stdin(std::process::Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = cmd
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .with_context(|| format!("não consegui executar {}", exe.display()))?;

    // `wait_timeout` exigiria outra dependência: fazemos a espera na mão, em passos curtos.
    let started = std::time::Instant::now();
    loop {
        match child.try_wait()? {
            Some(_) => break,
            None if started.elapsed() >= VERSION_TIMEOUT => {
                let _ = child.kill();
                bail!("`{} --version` não respondeu em {}s", exe.display(), VERSION_TIMEOUT.as_secs());
            }
            None => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    let out = child.wait_with_output()?;

    let stdout = String::from_utf8_lossy(&out.stdout);
    let line = stdout.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").to_string();
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        bail!("`{} --version` falhou ({}): {}", exe.display(), out.status, err.trim());
    }
    // O CLI imprime algo como "2.1.310 (Claude Code)". Qualquer outro programa é recusado.
    if !line.to_lowercase().contains("claude") {
        bail!("{} não parece o Claude Code (`--version` respondeu: {line:?})", exe.display());
    }
    Ok(line)
}

/// Resolve o `claude.exe` de uma configuração hipotética e valida rodando `--version`.
/// `path = None` usa a detecção automática (PATH e `~/.local/bin`).
fn check(base: &Config, path: Option<String>) -> Result<ClaudeCheck> {
    let path = path.map(|p| p.trim().to_string()).filter(|p| !p.is_empty());
    let auto = path.is_none();
    // Clonamos a config só para reaproveitar a mesma resolução usada pelo resto do app.
    let mut probe_cfg = base.clone();
    probe_cfg.claude_path = path;
    let exe = accounts::claude_exe(&probe_cfg)?;
    let version = probe_version(&exe)?;
    Ok(ClaudeCheck { path: exe.to_string_lossy().into_owned(), version, auto })
}

/// Valida um caminho de `claude.exe` **sem** gravar na configuração.
///
/// `path: None` testa a detecção automática (útil no botão "Procurar de novo" da faixa).
#[tauri::command(rename_all = "snake_case")]
pub async fn check_claude_path<R: Runtime>(app: AppHandle<R>, path: Option<String>) -> CmdResult<ClaudeCheck> {
    let cfg = state::config(&app);
    state::blocking(move || check(&cfg, path)).await
}

/// Valida e grava o caminho do `claude.exe` em `claude_path` (`config.toml`).
///
/// `path: None` **limpa** o campo, voltando à detecção automática (e só grava se a detecção
/// automática funcionar). Emite `config-changed`, então a UI recarrega sozinha.
#[tauri::command(rename_all = "snake_case")]
pub async fn set_claude_path<R: Runtime>(app: AppHandle<R>, path: Option<String>) -> CmdResult<ClaudeCheck> {
    let cfg = state::config(&app);
    let wanted = path.map(|p| p.trim().to_string()).filter(|p| !p.is_empty());

    // Validar e decidir o que gravar roda tudo fora da thread do runtime: cada `check` executa
    // `claude --version`, que pode demorar alguns segundos.
    let (checked, keep) = {
        let (cfg, wanted) = (cfg.clone(), wanted.clone());
        state::blocking(move || {
            let checked = check(&cfg, wanted.clone())?;
            // Se a detecção automática já acharia o mesmo executável, deixamos `claude_path`
            // vazio: assim uma atualização do CLI que mude a pasta continua funcionando sozinha.
            let auto_igual = wanted.is_some() && matches!(check(&cfg, None), Ok(a) if a.path.eq_ignore_ascii_case(&checked.path));
            let keep = wanted.filter(|_| !auto_igual);
            Ok((checked, keep))
        })
        .await?
    };

    state::mutate_config(&app, |c| {
        c.claude_path = keep;
        Ok(())
    })
    .map_err(|e| fail(format!("não consegui salvar a configuração: {e:#}")))?;
    Ok(checked)
}

command_group!(check_claude_path, set_claude_path);

/// Nada a inicializar neste módulo (existe para manter a mesma forma dos outros grupos).
pub fn setup<R: Runtime>(_app: &mut tauri::App<R>) -> anyhow::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Um executável que não é o Claude Code precisa ser recusado (e não gravado).
    #[test]
    fn rejects_non_claude_executable() {
        let cfg = Config::default();
        let other = if cfg!(windows) { r"C:\Windows\System32\where.exe" } else { "/bin/echo" };
        if !PathBuf::from(other).is_file() {
            return; // ambiente sem o binário de referência: nada a testar.
        }
        let err = check(&cfg, Some(other.into())).unwrap_err().to_string();
        assert!(err.contains("não parece o Claude Code") || err.contains("falhou"), "erro inesperado: {err}");
    }

    /// Caminho inexistente: erro claro, vindo de `accounts::claude_exe`.
    #[test]
    fn rejects_missing_path() {
        let cfg = Config::default();
        let err = check(&cfg, Some(r"Z:\nao\existe\claude.exe".into())).unwrap_err().to_string();
        assert!(err.contains("não existe"), "erro inesperado: {err}");
    }
}
