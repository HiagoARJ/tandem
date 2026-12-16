//! Pastas de contexto de uma conversa: onde o Claude Code deixa o que gera durante a sessão
//! (imagens, `.json`, planilhas, scripts...), para o cabeçalho do chat listar e abrir.
//!
//! Duas raízes, ambas do próprio CLI:
//! - **temporária**, `%TEMP%\claude\<pasta do projeto codificada>\<id da sessão>\`, com
//!   `scratchpad\` (rascunhos e arquivos gerados), `tasks\` (saída de comandos em segundo plano)
//!   e `images\` (imagens coladas na conversa). A letra do disco vem às vezes maiúscula, às
//!   vezes minúscula (`C--Users-...` e `c--Users-...`), então a pasta é achada sem diferenciar;
//! - **da conta**, ao lado do `.jsonl`: `<id da sessão>\` (`subagents\`, `tool-results\`) e a
//!   `memory\` do projeto.
//!
//! Abrir arquivo ([`context_open`]) só vale DENTRO dessas raízes, e o que roda ao ser aberto
//! (script, executável) não é aberto: o Explorer abre com o arquivo selecionado. No Windows,
//! "abrir" um `.py` ou `.ps1` gerado pela IA pode executá-lo.

use super::sessions::checked_transcript_path;
use crate::error::{fail, CmdResult};
use crate::state::{self, blocking};
use anyhow::Result;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;
use tandem_core::paths;
use tauri::{AppHandle, Runtime};

/// Arquivos listados por pasta (os mais recentes).
const MAX_FILES: usize = 60;
/// Profundidade da varredura dentro de cada pasta.
const MAX_DEPTH: usize = 4;

/// Extensões que EXECUTAM ao ser abertas no Windows: essas só aparecem no Explorer.
const EXECUTAVEIS: &[&str] = &[
    "bat", "cmd", "com", "cpl", "exe", "hta", "jar", "js", "jse", "lnk", "msc", "msi", "msp", "ps1", "psm1", "py", "pyw", "reg", "scr", "sh", "vbe",
    "vbs", "ws", "wsf", "wsh",
];

#[derive(Debug, Clone, Serialize)]
pub struct ContextFile {
    pub name: String,
    /// Caminho relativo à pasta (com `/`), para mostrar subpastas.
    pub rel: String,
    pub path: String,
    pub size: u64,
    pub modified_ms: u64,
    /// Abrir executaria o arquivo: a interface oferece só "mostrar no Explorer".
    pub executable: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct ContextDir {
    /// `scratchpad` | `tasks` | `images` | `session` | `memory`.
    pub kind: String,
    pub label: String,
    pub path: String,
    /// Os mais recentes primeiro, até [`MAX_FILES`].
    pub files: Vec<ContextFile>,
    /// Quantos arquivos a pasta tem ao todo (até a profundidade varrida).
    pub total: usize,
}

/// `%TEMP%\claude`, a raiz temporária do CLI.
fn temp_root() -> PathBuf {
    std::env::temp_dir().join("claude")
}

/// `%TEMP%\claude\<projeto>\<sessão>`, se existir.
fn temp_session_dir(cwd: &str, session_id: &str) -> Option<PathBuf> {
    let slug = paths::encode_project_dir(cwd.trim_end_matches(['\\', '/']));
    let projeto = std::fs::read_dir(temp_root()).ok()?.flatten().find(|e| e.file_name().to_string_lossy().eq_ignore_ascii_case(&slug))?;
    Some(projeto.path().join(session_id)).filter(|p| p.is_dir())
}

fn is_executable(p: &Path) -> bool {
    p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).is_some_and(|e| EXECUTAVEIS.contains(&e.as_str()))
}

fn scan(kind: &str, label: &str, dir: &Path) -> Option<ContextDir> {
    if !dir.is_dir() {
        return None;
    }
    // Sem os filtros de `.gitignore` e de ocultos: aqui interessa TUDO o que o CLI deixou.
    let walker = ignore::WalkBuilder::new(dir).standard_filters(false).max_depth(Some(MAX_DEPTH)).build();
    let mut files: Vec<ContextFile> = walker
        .flatten()
        .filter(|e| e.file_type().is_some_and(|t| t.is_file()))
        .filter_map(|e| {
            let meta = e.metadata().ok()?;
            let p = e.path();
            Some(ContextFile {
                name: p.file_name()?.to_string_lossy().into_owned(),
                rel: p.strip_prefix(dir).ok()?.to_string_lossy().replace('\\', "/"),
                path: p.to_string_lossy().into_owned(),
                size: meta.len(),
                modified_ms: meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64).unwrap_or(0),
                executable: is_executable(p),
            })
        })
        .collect();
    let total = files.len();
    files.sort_by_key(|f| std::cmp::Reverse(f.modified_ms));
    files.truncate(MAX_FILES);
    Some(ContextDir { kind: kind.into(), label: label.into(), path: dir.to_string_lossy().into_owned(), files, total })
}

fn list(cwd: &str, session_id: &str, transcript: Option<&Path>) -> Vec<ContextDir> {
    let mut out = vec![];
    if let Some(tmp) = temp_session_dir(cwd, session_id) {
        out.extend(scan("scratchpad", "Scratchpad", &tmp.join("scratchpad")));
        out.extend(scan("images", "Imagens coladas", &tmp.join("images")));
        out.extend(scan("tasks", "Saídas de comandos em segundo plano", &tmp.join("tasks")));
    }
    if let Some(t) = transcript {
        out.extend(scan("session", "Sessão no CLI (sub-agentes e resultados de ferramentas)", &t.with_extension("")));
        if let Some(proj) = t.parent() {
            out.extend(scan("memory", "Memória do projeto", &proj.join("memory")));
        }
    }
    out
}

/// O arquivo está dentro de uma das raízes de contexto (temporária do CLI ou `projects/` de
/// alguma conta)?
pub(crate) fn inside_roots<R: Runtime>(app: &AppHandle<R>, path: &str) -> bool {
    if path.contains("..") {
        return false;
    }
    let cfg = state::config(app);
    paths::has_prefix(path, &temp_root().to_string_lossy())
        || cfg.accounts.iter().any(|a| paths::has_prefix(path, &a.projects_dir().to_string_lossy()))
}

fn open(path: &Path, reveal: bool) -> Result<()> {
    #[cfg(windows)]
    {
        if reveal || is_executable(path) {
            // `/select,` abre a pasta com o arquivo selecionado. Tem de ir num argumento só.
            std::process::Command::new("explorer").arg(format!("/select,{}", path.display())).spawn()?;
        } else {
            std::process::Command::new("rundll32").arg("url.dll,FileProtocolHandler").arg(path).spawn()?;
        }
    }
    #[cfg(not(windows))]
    let _ = (path, reveal);
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Comandos
// ---------------------------------------------------------------------------------------------

/// Pastas de contexto da sessão `session_id` (aberta em `cwd`), só as que existem.
/// `transcript` é o `.jsonl` da conversa (dá as pastas do lado da conta).
#[tauri::command(rename_all = "snake_case")]
pub async fn context_dirs<R: Runtime>(app: AppHandle<R>, cwd: String, session_id: String, transcript: Option<String>) -> CmdResult<Vec<ContextDir>> {
    // O id vira nome de pasta: só o formato de id do CLI.
    if session_id.is_empty() || !session_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return Err(fail("id de sessão inválido"));
    }
    let transcript = match transcript {
        Some(t) => Some(checked_transcript_path(&app, &t)?),
        None => None,
    };
    blocking(move || Ok(list(&cwd, &session_id, transcript.as_deref()))).await
}

/// Abre um arquivo das pastas de contexto no programa padrão (`reveal`: mostra no Explorer).
/// Script e executável sempre só aparecem no Explorer.
#[tauri::command(rename_all = "snake_case")]
pub async fn context_open<R: Runtime>(app: AppHandle<R>, path: String, reveal: Option<bool>) -> CmdResult<()> {
    let p = PathBuf::from(&path);
    if !p.is_file() || !inside_roots(&app, &path) {
        return Err(fail(format!("arquivo fora das pastas de contexto: {path}")));
    }
    open(&p, reveal.unwrap_or(false))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scans_newest_first_and_flags_scripts() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        std::fs::create_dir_all(d.join("sub")).unwrap();
        std::fs::write(d.join("velho.json"), "{}").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        std::fs::write(d.join("sub/script.py"), "print(1)").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        std::fs::write(d.join("novo.png"), [0u8; 4]).unwrap();

        let c = scan("scratchpad", "Scratchpad", d).unwrap();
        assert_eq!(c.total, 3);
        assert_eq!(c.files.iter().map(|f| f.rel.as_str()).collect::<Vec<_>>(), vec!["novo.png", "sub/script.py", "velho.json"]);
        assert!(c.files.iter().find(|f| f.name == "script.py").unwrap().executable);
        assert!(!c.files.iter().find(|f| f.name == "novo.png").unwrap().executable);
        assert!(scan("x", "x", &d.join("nao-existe")).is_none());
    }

    #[test]
    fn finds_temp_dir_ignoring_drive_letter_case() {
        let sid = format!("teste-tandem-{}", std::process::id());
        let slug_maiusculo = paths::encode_project_dir(r"C:\Projeto\Tandem Teste");
        let dir = temp_root().join(&slug_maiusculo).join(&sid);
        std::fs::create_dir_all(dir.join("scratchpad")).unwrap();
        // O `cwd` com a letra minúscula ainda acha a pasta com a maiúscula.
        let achada = temp_session_dir(r"c:\Projeto\Tandem Teste\", &sid);
        let _ = std::fs::remove_dir_all(temp_root().join(&slug_maiusculo));
        assert_eq!(achada.map(|p| p.file_name().unwrap().to_string_lossy().into_owned()), Some(sid));
    }
}

command_group!(context_dirs, context_open);
