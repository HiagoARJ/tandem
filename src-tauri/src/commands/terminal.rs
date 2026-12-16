//! Terminal integrado: um shell de verdade (PowerShell, cmd, Git Bash, WSL...) num pseudoterminal,
//! no painel de baixo, ao lado das execuções de scripts.
//!
//! - **Pseudoterminal:** o `portable-pty` usa o ConPTY do Windows. Diferente do executor de
//!   scripts (canos simples), aqui o shell acha que está num console: prompt, cores, setas,
//!   Ctrl+C e programas interativos (`vim`, `htop`, o próprio `claude`) funcionam.
//! - **Quais shells:** só os detectados nesta máquina ([`detect_shells`]). A interface escolhe
//!   pelo `id`; caminho de executável nunca vem dela.
//! - **Saída:** bytes do pseudoterminal vão em pedaços no evento `term-output` (o xterm.js da
//!   interface interpreta as sequências). Também fica guardada aqui, até [`MAX_OUTPUT`], para a
//!   interface se recompor depois de um recarregamento ([`term_list`]).
//! - **Fim:** quando o shell sai, `term-exit`. Fechar a aba ou a janela mata a árvore inteira
//!   (`taskkill /T`): um servidor iniciado no terminal não fica órfão prendendo a porta.
//! - **Janelas:** cada terminal é da janela que o abriu (`Term::window`). Só ela recebe a saída
//!   e o vê no `term_list`; os outros eventos do app continuam indo para todas.

use super::runner::kill_tree;
use crate::error::CmdResult;
use crate::state::{blocking, lock};
use anyhow::{bail, Context, Result};
use portable_pty::{native_pty_system, ChildKiller, CommandBuilder, MasterPty, PtySize};
use serde::Serialize;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, Runtime};

/// Eventos emitidos para a interface.
pub mod events {
    /// Pedaço de saída. Payload: `{ "id": 1, "data": "texto" }`.
    pub const OUTPUT: &str = "term-output";
    /// O shell saiu. Payload: [`super::TermInfo`].
    pub const EXIT: &str = "term-exit";
}

/// Saída guardada por terminal. Passando disso, o começo é descartado.
const MAX_OUTPUT: usize = 256 * 1024;

/// Um shell disponível nesta máquina.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Shell {
    /// `pwsh` | `powershell` | `cmd` | `gitbash` | `wsl` | `bash` | `zsh` | `sh`.
    pub id: String,
    /// Nome mostrado no menu.
    pub label: String,
    pub path: String,
    #[serde(skip)]
    pub args: Vec<String>,
}

/// Executável `name` no PATH do app.
fn which(name: &str) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join(name)).find(|p| p.is_file())
}

fn shell(id: &str, label: &str, path: PathBuf, args: &[&str]) -> Shell {
    Shell { id: id.into(), label: label.into(), path: path.to_string_lossy().into_owned(), args: args.iter().map(|a| a.to_string()).collect() }
}

/// Shells instalados, na ordem do menu. O primeiro é o padrão.
#[cfg(windows)]
pub fn detect_shells() -> Vec<Shell> {
    let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
    let system = env("SystemRoot").unwrap_or_else(|| PathBuf::from(r"C:\Windows")).join("System32");
    let program_files = env("ProgramFiles").unwrap_or_else(|| PathBuf::from(r"C:\Program Files"));
    let mut out = vec![];

    if let Some(p) = which("pwsh.exe").or_else(|| Some(program_files.join(r"PowerShell\7\pwsh.exe")).filter(|p| p.is_file())) {
        out.push(shell("pwsh", "PowerShell 7", p, &["-NoLogo"]));
    }
    let ps = system.join(r"WindowsPowerShell\v1.0\powershell.exe");
    if ps.is_file() {
        out.push(shell("powershell", "Windows PowerShell", ps, &["-NoLogo"]));
    }
    let cmd = env("ComSpec").filter(|p| p.is_file()).unwrap_or_else(|| system.join("cmd.exe"));
    out.push(shell("cmd", "Prompt de Comando", cmd, &[]));

    // Git Bash: o `bin\bash.exe` da instalação do Git (é ele que monta o ambiente MSYS). O `git`
    // do PATH fica em `<Git>\cmd\git.exe` ou `<Git>\mingw64\bin\git.exe`.
    let mut gits: Vec<PathBuf> = vec![];
    if let Some(git) = which("git.exe") {
        gits.extend(git.ancestors().skip(2).take(2).map(Path::to_path_buf));
    }
    gits.push(program_files.join("Git"));
    if let Some(local) = env("LOCALAPPDATA") {
        gits.push(local.join(r"Programs\Git"));
    }
    if let Some(bash) = gits.iter().map(|g| g.join(r"bin\bash.exe")).find(|p| p.is_file()) {
        out.push(shell("gitbash", "Git Bash", bash, &["--login", "-i"]));
    }

    let wsl = system.join("wsl.exe");
    if wsl.is_file() {
        out.push(shell("wsl", "WSL", wsl, &[]));
    }
    out
}

#[cfg(not(windows))]
pub fn detect_shells() -> Vec<Shell> {
    let mut out: Vec<Shell> = vec![];
    if let Some(p) = std::env::var_os("SHELL").map(PathBuf::from).filter(|p| p.is_file()) {
        let id = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "sh".into());
        out.push(shell(&id, &id, p, &["-l"]));
    }
    for (id, path) in [("bash", "/bin/bash"), ("zsh", "/bin/zsh"), ("sh", "/bin/sh")] {
        if Path::new(path).is_file() && !out.iter().any(|s| s.id == id) {
            out.push(shell(id, id, PathBuf::from(path), &["-l"]));
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Terminais
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct TermInfo {
    pub id: u64,
    /// `id` do [`Shell`].
    pub shell: String,
    /// Nome do shell (rótulo da aba).
    pub label: String,
    pub cwd: String,
    /// Milissegundos desde a época.
    pub started: u64,
    pub running: bool,
    /// Código de saída do shell (ausente enquanto roda).
    pub code: Option<u32>,
}

/// Um terminal com a saída acumulada (para a interface se recompor).
#[derive(Debug, Clone, Serialize)]
pub struct TermView {
    #[serde(flatten)]
    pub info: TermInfo,
    pub output: String,
}

struct Term {
    /// Rótulo da janela que abriu o terminal: só ela recebe a saída, e fechá-la mata o shell.
    window: String,
    info: Mutex<TermInfo>,
    output: Mutex<String>,
    /// Some quando o shell sai: soltar o lado mestre fecha o pseudoconsole.
    master: Mutex<Option<Box<dyn MasterPty + Send>>>,
    writer: Mutex<Option<Box<dyn Write + Send>>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    pid: Option<u32>,
}

impl Term {
    fn push(&self, text: &str) {
        let mut out = lock(&self.output);
        out.push_str(text);
        if out.len() > MAX_OUTPUT {
            // Corta numa quebra de linha, para não começar no meio de uma sequência de escape.
            let mut from = out.len() - MAX_OUTPUT * 3 / 4;
            while !out.is_char_boundary(from) {
                from += 1;
            }
            let cut = out[from..].find('\n').map(|i| from + i + 1).unwrap_or(from);
            out.drain(..cut);
        }
    }

    fn kill(&self) {
        if !lock(&self.info).running {
            return;
        }
        match self.pid {
            Some(pid) => kill_tree(pid),
            None => {
                let _ = lock(&self.killer).kill();
            }
        }
    }
}

/// Estado gerenciado: os terminais abertos (vivos ou já encerrados, mas ainda na tela).
#[derive(Default)]
pub struct Terms {
    map: Mutex<HashMap<u64, Arc<Term>>>,
    next: AtomicU64,
}

#[derive(Clone, Serialize)]
struct OutputEvent<'a> {
    id: u64,
    data: &'a str,
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn size(cols: u16, rows: u16) -> PtySize {
    PtySize { rows: rows.max(2), cols: cols.max(10), pixel_width: 0, pixel_height: 0 }
}

/// Lê o pseudoterminal em pedaços e repassa como texto. Um caractere UTF-8 partido entre dois
/// pedaços espera o resto, em vez de virar `�`.
fn pump<R: Runtime>(mut reader: Box<dyn Read + Send>, term: Arc<Term>, app: AppHandle<R>, done: mpsc::Sender<()>) {
    let id = lock(&term.info).id;
    let mut buf = [0u8; 8192];
    let mut pending: Vec<u8> = vec![];
    loop {
        let n = match reader.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        pending.extend_from_slice(&buf[..n]);
        let valid = match std::str::from_utf8(&pending) {
            Ok(_) => pending.len(),
            Err(e) if e.error_len().is_none() => e.valid_up_to(),
            Err(_) => pending.len(),
        };
        if valid == 0 {
            continue;
        }
        let text = String::from_utf8_lossy(&pending[..valid]).into_owned();
        pending.drain(..valid);
        term.push(&text);
        let _ = app.emit_to(term.window.as_str(), events::OUTPUT, OutputEvent { id, data: &text });
    }
    let _ = done.send(());
}

/// Pasta inicial: a pedida, se existir; senão a pasta do usuário.
fn start_dir(cwd: Option<&str>) -> PathBuf {
    cwd.map(PathBuf::from)
        .filter(|p| p.is_dir())
        .or_else(|| std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from("."))
}

fn open<R: Runtime>(app: &AppHandle<R>, window: &str, shell_id: &str, cwd: Option<&str>, cols: u16, rows: u16) -> Result<TermInfo> {
    let shells = detect_shells();
    let Some(sh) = shells.iter().find(|s| s.id == shell_id) else {
        bail!("o shell '{shell_id}' não foi encontrado nesta máquina");
    };
    let cmd = CommandBuilder::new(&sh.path);
    spawn(app, window, &sh.id, &sh.label, cmd, &sh.args, &start_dir(cwd), cols, rows)
}

/// Programa que o terminal roda: o shell, ou o `claude` interativo do controle remoto.
/// `kind` e `label` vão para o [`TermInfo`] (aba do painel).
#[allow(clippy::too_many_arguments)]
fn spawn<R: Runtime>(
    app: &AppHandle<R>,
    window: &str,
    kind: &str,
    label: &str,
    mut cmd: CommandBuilder,
    args: &[String],
    dir: &Path,
    cols: u16,
    rows: u16,
) -> Result<TermInfo> {
    let pair = native_pty_system().openpty(size(cols, rows)).context("não consegui criar o pseudoterminal")?;
    cmd.args(args);
    cmd.cwd(dir);
    cmd.env("TERM", "xterm-256color");
    cmd.env("COLORTERM", "truecolor");
    // Aberto de dentro de outro Claude Code, o app herdaria esta marcação, e um `claude` rodado
    // no terminal acharia que está aninhado.
    cmd.env_remove("CLAUDECODE");
    let mut child = pair.slave.spawn_command(cmd).with_context(|| format!("não consegui iniciar {label}"))?;
    // O lado escravo é do shell agora; ficar com ele seguraria o pseudoconsole aberto.
    drop(pair.slave);
    let reader = pair.master.try_clone_reader().context("pseudoterminal sem leitura")?;
    let writer = pair.master.take_writer().context("pseudoterminal sem escrita")?;

    let terms = app.state::<Terms>();
    let id = terms.next.fetch_add(1, Ordering::SeqCst) + 1;
    let info = TermInfo {
        id,
        shell: kind.to_string(),
        label: label.to_string(),
        cwd: dir.to_string_lossy().into_owned(),
        started: now_ms(),
        running: true,
        code: None,
    };
    let term = Arc::new(Term {
        window: window.to_string(),
        info: Mutex::new(info.clone()),
        output: Mutex::new(String::new()),
        master: Mutex::new(Some(pair.master)),
        writer: Mutex::new(Some(writer)),
        killer: Mutex::new(child.clone_killer()),
        pid: child.process_id(),
    });
    lock(&terms.map).insert(id, term.clone());

    let (done_tx, done_rx) = mpsc::channel();
    std::thread::Builder::new().name(format!("term-{id}-out")).spawn({
        let (term, app) = (term.clone(), app.clone());
        move || pump(reader, term, app, done_tx)
    })?;
    let app = app.clone();
    std::thread::Builder::new().name(format!("term-{id}")).spawn(move || {
        let code = child.wait().ok().map(|s| s.exit_code());
        // Fechar o pseudoconsole é o que entrega o fim da leitura no Windows; o leitor ganha um
        // instante para esvaziar o que faltava antes de anunciar o fim.
        lock(&term.writer).take();
        lock(&term.master).take();
        let _ = done_rx.recv_timeout(Duration::from_millis(800));
        let fim = {
            let mut i = lock(&term.info);
            i.running = false;
            i.code = code;
            i.clone()
        };
        let _ = app.emit_to(term.window.as_str(), events::EXIT, fim);
    })?;
    Ok(info)
}

fn find<R: Runtime>(app: &AppHandle<R>, id: u64) -> Result<Arc<Term>> {
    lock(&app.state::<Terms>().map).get(&id).cloned().with_context(|| format!("o terminal {id} não existe mais"))
}

/// Mata os terminais da janela `window` (ela fechou). Quem chama é `window::closed`.
pub fn shutdown_window<R: Runtime>(app: &AppHandle<R>, window: &str) {
    let Some(terms) = app.try_state::<Terms>() else { return };
    let dela: Vec<Arc<Term>> = {
        let mut map = lock(&terms.map);
        let ids: Vec<u64> = map.iter().filter(|(_, t)| t.window == window).map(|(id, _)| *id).collect();
        ids.iter().filter_map(|id| map.remove(id)).collect()
    };
    for t in dela {
        t.kill();
    }
}

// ---------------------------------------------------------------------------------------------
// Comandos
// ---------------------------------------------------------------------------------------------

/// Shells disponíveis nesta máquina (o primeiro é o padrão).
#[tauri::command(rename_all = "snake_case")]
pub async fn term_shells() -> CmdResult<Vec<Shell>> {
    blocking(|| Ok(detect_shells())).await
}

/// Abre um terminal com o shell `shell` em `cwd`. A saída chega em `term-output`.
#[tauri::command(rename_all = "snake_case")]
pub async fn term_open<R: Runtime>(
    app: AppHandle<R>,
    window: tauri::WebviewWindow<R>,
    shell: String,
    cwd: Option<String>,
    cols: u16,
    rows: u16,
) -> CmdResult<TermInfo> {
    let label = window.label().to_string();
    blocking(move || open(&app, &label, &shell, cwd.as_deref(), cols, rows)).await
}

/// Controle remoto: abre a conversa `session_id` no Claude Code INTERATIVO, num terminal, com o
/// Remote Control ligado (`claude --resume <id> --remote-control <nome>`). O link para continuar
/// pelo claude.ai ou pelo app do celular aparece no próprio terminal.
///
/// Por que um terminal: o Remote Control só existe na sessão interativa — no modo `-p` em que o
/// Tandem roda o chat, não há comando nem evento dele. Roda com a pasta de configuração da conta
/// DONA (o login claude.ai dela); token emprestado (`CLAUDE_CODE_OAUTH_TOKEN`) não abre sessão
/// remota, então é removido. Quem chama fecha antes o processo do chat da aba.
#[tauri::command(rename_all = "snake_case")]
#[allow(clippy::too_many_arguments)]
pub async fn term_open_remote<R: Runtime>(
    app: AppHandle<R>,
    window: tauri::WebviewWindow<R>,
    account: String,
    cwd: String,
    session_id: String,
    name: String,
    cols: u16,
    rows: u16,
) -> CmdResult<TermInfo> {
    let label = window.label().to_string();
    blocking(move || {
        if session_id.is_empty() || !session_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            bail!("id de sessão inválido");
        }
        let dir = PathBuf::from(&cwd);
        if !dir.is_dir() {
            bail!("pasta do projeto não existe: {cwd}");
        }
        let cfg = crate::state::config(&app);
        let acc = cfg.account(&account).with_context(|| format!("conta '{account}' não existe"))?;
        let exe = tandem_core::accounts::claude_exe(&cfg)?;
        let mut cmd = CommandBuilder::new(&exe);
        match acc.env() {
            Some((k, v)) => cmd.env(k, v),
            None => cmd.env_remove("CLAUDE_CONFIG_DIR"),
        }
        cmd.env_remove("CLAUDE_CODE_OAUTH_TOKEN");
        // Nome da sessão no claude.ai: o título da conversa, sem quebra de linha.
        let nome: String = name.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(80).collect();
        let args = vec!["--resume".to_string(), session_id, "--remote-control".to_string(), if nome.is_empty() { "Tandem".into() } else { nome }];
        spawn(&app, &label, "remote", "Controle remoto", cmd, &args, &dir, cols, rows)
    })
    .await
}

/// Manda o que o usuário digitou (ou colou) para o shell.
#[tauri::command(rename_all = "snake_case")]
pub async fn term_write<R: Runtime>(app: AppHandle<R>, id: u64, data: String) -> CmdResult<()> {
    blocking(move || {
        let term = find(&app, id)?;
        let mut w = lock(&term.writer);
        let w = w.as_mut().context("o terminal já foi encerrado")?;
        w.write_all(data.as_bytes())?;
        w.flush()?;
        Ok(())
    })
    .await
}

/// O painel mudou de tamanho: o shell precisa saber, senão quebra as linhas no lugar errado.
#[tauri::command(rename_all = "snake_case")]
pub async fn term_resize<R: Runtime>(app: AppHandle<R>, id: u64, cols: u16, rows: u16) -> CmdResult<()> {
    blocking(move || {
        let term = find(&app, id)?;
        if let Some(m) = lock(&term.master).as_ref() {
            m.resize(size(cols, rows))?;
        }
        Ok(())
    })
    .await
}

/// Fecha um terminal (matando o shell e o que ele tiver iniciado, se ainda estiver rodando).
#[tauri::command(rename_all = "snake_case")]
pub async fn term_close<R: Runtime>(app: AppHandle<R>, id: u64) -> CmdResult<()> {
    blocking(move || {
        if let Some(t) = lock(&app.state::<Terms>().map).remove(&id) {
            t.kill();
        }
        Ok(())
    })
    .await
}

/// Terminais desta janela, com a saída acumulada, do mais antigo para o mais novo.
#[tauri::command(rename_all = "snake_case")]
pub async fn term_list<R: Runtime>(app: AppHandle<R>, window: tauri::WebviewWindow<R>) -> CmdResult<Vec<TermView>> {
    let terms = app.state::<Terms>();
    let mut out: Vec<TermView> = lock(&terms.map)
        .values()
        .filter(|t| t.window == window.label())
        .map(|t| TermView { info: lock(&t.info).clone(), output: lock(&t.output).clone() })
        .collect();
    out.sort_by_key(|t| t.info.id);
    Ok(out)
}

/// Registra o estado. O encerramento ao fechar uma janela fica em `window::closed`.
pub fn setup<R: Runtime>(app: &mut tauri::App<R>) -> anyhow::Result<()> {
    app.manage(Terms::default());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_at_least_one_shell() {
        let shells = detect_shells();
        assert!(!shells.is_empty());
        assert!(shells.iter().all(|s| Path::new(&s.path).is_file()));
        #[cfg(windows)]
        assert!(shells.iter().any(|s| s.id == "cmd"));
    }

    #[test]
    fn start_dir_falls_back_to_home() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(start_dir(Some(&tmp.path().to_string_lossy())), tmp.path());
        assert!(start_dir(Some(r"Z:\nao\existe\mesmo")).is_dir());
        assert!(start_dir(None).is_dir());
    }

    /// Um shell de verdade num pseudoterminal: o que se escreve chega, e a saída volta.
    #[cfg(windows)]
    #[test]
    fn cmd_echoes_through_the_pty() {
        let pair = native_pty_system().openpty(size(80, 24)).unwrap();
        let mut cmd = CommandBuilder::new("cmd.exe");
        cmd.args(["/D", "/Q", "/K", "echo pronto-tandem"]);
        let mut child = pair.slave.spawn_command(cmd).unwrap();
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader().unwrap();
        let mut writer = pair.master.take_writer().unwrap();
        let (tx, rx) = mpsc::channel::<String>();
        std::thread::spawn(move || {
            let mut buf = [0u8; 4096];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 || tx.send(String::from_utf8_lossy(&buf[..n]).into_owned()).is_err() {
                    break;
                }
            }
        });
        let mut tudo = String::new();
        let esperar = |tudo: &mut String, alvo: &str| {
            let fim = std::time::Instant::now() + Duration::from_secs(10);
            while !tudo.contains(alvo) && std::time::Instant::now() < fim {
                if let Ok(s) = rx.recv_timeout(Duration::from_millis(200)) {
                    tudo.push_str(&s);
                }
            }
            tudo.contains(alvo)
        };
        // O ConPTY abre perguntando onde está o cursor (`ESC[6n`) e segura o resto até ouvir a
        // resposta. No app quem responde é o xterm.js; aqui, o teste.
        assert!(esperar(&mut tudo, "\x1b[6n"), "saída: {tudo:?}");
        writer.write_all(b"\x1b[1;1R").unwrap();
        writer.flush().unwrap();
        assert!(esperar(&mut tudo, "pronto-tandem"), "saída: {tudo:?}");
        // O eco do que foi digitado também volta; o resultado da conta, só se o shell rodou.
        writer.write_all(b"set /a 6*7\r\n").unwrap();
        writer.flush().unwrap();
        assert!(esperar(&mut tudo, "42"), "saída: {tudo:?}");
        writer.write_all(b"exit 3\r\n").unwrap();
        writer.flush().unwrap();
        assert_eq!(child.wait().unwrap().exit_code(), 3);
    }
}

command_group!(term_shells, term_open, term_open_remote, term_write, term_resize, term_close, term_list);
