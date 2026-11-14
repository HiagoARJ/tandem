//! Executor de scripts do `package.json`: lê os pacotes de um repositório, roda um script
//! (`npm run start:dev`) como processo filho e transmite a saída para o painel "Execução".
//!
//! - **Qual gerenciador:** o do campo `packageManager`, senão o do arquivo de trava mais próximo
//!   (`pnpm-lock.yaml`, `yarn.lock`, `bun.lock`), senão `npm`.
//! - **Como roda:** no Windows, `cmd /C <gerenciador> run <script>` (os gerenciadores são `.cmd`).
//!   Se o gerenciador não estiver no PATH do app — caso de quem usa fnm/nvm só pelo perfil do
//!   shell —, roda pelo PowerShell **com** o perfil, que é onde esses gerenciadores se ligam.
//! - **Saída:** stdout e stderr vão em pedaços no evento `run-output`; o fim, em `run-exit`.
//!   O texto também fica guardado aqui (até [`MAX_OUTPUT`]) para a interface se recompor depois
//!   de um recarregamento ([`run_list`]).
//! - **Parar:** mata a árvore inteira (`taskkill /T`): o `npm` é só o pai do `node` que serve.
//!   Fechar a janela para tudo — um servidor de desenvolvimento órfão prenderia a porta.
//!
//! Só scripts que existem no `package.json` rodam: o nome vem da interface, mas é conferido no
//! arquivo antes de virar linha de comando.

use crate::error::CmdResult;
use crate::state::{blocking, lock};
use anyhow::{bail, Context, Result};
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, Runtime};

/// Eventos emitidos para a interface.
pub mod events {
    /// Pedaço de saída. Payload: `{ "id": 1, "data": "texto" }`.
    pub const OUTPUT: &str = "run-output";
    /// O processo terminou. Payload: [`super::RunInfo`].
    pub const EXIT: &str = "run-exit";
}

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Saída guardada por execução. Passando disso, o começo é descartado.
const MAX_OUTPUT: usize = 512 * 1024;
/// Profundidade da busca por `package.json` (monorepo: `apps/web/package.json`).
const SCAN_DEPTH: usize = 4;
/// Teto de pacotes listados por repositório.
const MAX_PACKAGES: usize = 80;
const MANAGERS: &[&str] = &["npm", "pnpm", "yarn", "bun"];

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Script {
    pub name: String,
    /// A linha do script, como está no `package.json`.
    pub command: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Package {
    /// Pasta do `package.json` (é o `cwd` da execução).
    pub dir: String,
    /// Caminho relativo à raiz pesquisada (`""` = a própria raiz).
    pub rel: String,
    /// Campo `name`, ou o nome da pasta.
    pub name: String,
    /// `npm` | `pnpm` | `yarn` | `bun`.
    pub manager: String,
    pub scripts: Vec<Script>,
}

/// Gerenciador de pacotes de `dir`: `packageManager` do próprio `package.json`, senão o arquivo
/// de trava mais próximo subindo até `root`.
fn manager_for(dir: &Path, root: &Path, json: &Value) -> String {
    if let Some(pm) = json.get("packageManager").and_then(Value::as_str) {
        let name = pm.split('@').next().unwrap_or("");
        if MANAGERS.contains(&name) {
            return name.to_string();
        }
    }
    const LOCKS: &[(&str, &str)] =
        &[("pnpm-lock.yaml", "pnpm"), ("yarn.lock", "yarn"), ("bun.lock", "bun"), ("bun.lockb", "bun"), ("package-lock.json", "npm")];
    for d in dir.ancestors() {
        if let Some((_, m)) = LOCKS.iter().find(|(f, _)| d.join(f).is_file()) {
            return m.to_string();
        }
        if d == root {
            break;
        }
    }
    "npm".to_string()
}

fn read_package(file: &Path, root: &Path) -> Option<Package> {
    let json: Value = serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()?;
    let dir = file.parent()?;
    let scripts: Vec<Script> = json
        .get("scripts")
        .and_then(Value::as_object)
        .map(|m| m.iter().filter_map(|(k, v)| Some(Script { name: k.clone(), command: v.as_str()?.to_string() })).collect())
        .unwrap_or_default();
    if scripts.is_empty() {
        return None;
    }
    let rel = dir.strip_prefix(root).ok()?.to_string_lossy().replace('\\', "/");
    let folder = dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let name = json.get("name").and_then(Value::as_str).filter(|n| !n.is_empty()).map(str::to_string).unwrap_or(folder);
    Some(Package { dir: dir.to_string_lossy().into_owned(), rel, name, manager: manager_for(dir, root, &json), scripts })
}

/// Pacotes com scripts dentro de `root` (respeita o `.gitignore`; nunca entra em `node_modules`).
pub fn scan_packages(root: &Path) -> Vec<Package> {
    let walker = ignore::WalkBuilder::new(root).max_depth(Some(SCAN_DEPTH)).filter_entry(|e| e.file_name() != "node_modules").build();
    let mut out: Vec<Package> = walker
        .flatten()
        .filter(|e| e.file_name() == "package.json" && e.file_type().is_some_and(|t| t.is_file()))
        .filter_map(|e| read_package(e.path(), root))
        .take(MAX_PACKAGES)
        .collect();
    // A raiz primeiro; o resto por caminho.
    out.sort_by(|a, b| (!a.rel.is_empty(), &a.rel).cmp(&(!b.rel.is_empty(), &b.rel)));
    out
}

// ---------------------------------------------------------------------------------------------
// Execuções
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize)]
pub struct RunInfo {
    pub id: u64,
    pub cwd: String,
    /// Nome do pacote (para o rótulo da aba).
    pub package: String,
    pub script: String,
    /// Linha mostrada no topo: `pnpm run start:dev`.
    pub command: String,
    /// Milissegundos desde a época.
    pub started: u64,
    pub running: bool,
    /// Código de saída (ausente enquanto roda, ou quando o processo foi morto por sinal).
    pub code: Option<i32>,
    /// Parado pelo usuário (o código de saída, nesse caso, não é erro do script).
    pub stopped: bool,
}

/// Uma execução com a saída acumulada (para a interface se recompor).
#[derive(Debug, Clone, Serialize)]
pub struct RunView {
    #[serde(flatten)]
    pub info: RunInfo,
    pub output: String,
}

struct Run {
    info: Mutex<RunInfo>,
    output: Mutex<String>,
    pid: u32,
}

impl Run {
    fn push(&self, text: &str) {
        let mut out = lock(&self.output);
        out.push_str(text);
        if out.len() > MAX_OUTPUT {
            // Corta o começo numa quebra de linha, para não sobrar meia linha (nem meio caractere).
            let mut from = out.len() - MAX_OUTPUT * 3 / 4;
            while !out.is_char_boundary(from) {
                from += 1;
            }
            let cut = out[from..].find('\n').map(|i| from + i + 1).unwrap_or(from);
            out.drain(..cut);
        }
    }
}

/// Estado gerenciado: as execuções vivas e as que terminaram mas ainda estão na tela.
#[derive(Default)]
pub struct Runs {
    map: Mutex<HashMap<u64, Arc<Run>>>,
    next: AtomicU64,
}

#[derive(Clone, Serialize)]
struct OutputEvent<'a> {
    id: u64,
    data: &'a str,
}

/// O executável `name` está no PATH do app?
fn on_path(name: &str) -> bool {
    let exts: &[&str] = if cfg!(windows) { &[".cmd", ".exe", ".bat"] } else { &[""] };
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| exts.iter().any(|e| d.join(format!("{name}{e}")).is_file())))
}

/// Linha de comando de `<manager> run <script>` para esta máquina.
fn build_command(manager: &str, script: &str) -> Command {
    #[cfg(windows)]
    {
        if on_path(manager) {
            let mut c = Command::new("cmd");
            c.args(["/D", "/C", manager, "run", script]);
            return c;
        }
        // Fora do PATH do app: o perfil do PowerShell é onde fnm/nvm/volta se ligam.
        let shell = if on_path("pwsh") { "pwsh" } else { "powershell" };
        let mut c = Command::new(shell);
        c.args(["-NoLogo", "-NonInteractive", "-Command", &format!("{manager} run '{}'", script.replace('\'', "''"))]);
        c
    }
    #[cfg(not(windows))]
    {
        let mut c = Command::new(manager);
        c.args(["run", script]);
        c
    }
}

/// Confere o pedido contra o `package.json` e devolve `(nome do pacote, gerenciador)`.
fn validate(cwd: &Path, script: &str, manager: &str) -> Result<String> {
    if !MANAGERS.contains(&manager) {
        bail!("gerenciador de pacotes desconhecido: {manager}");
    }
    let pkg = read_package(&cwd.join("package.json"), cwd).with_context(|| format!("não há package.json com scripts em {}", cwd.display()))?;
    if !pkg.scripts.iter().any(|s| s.name == script) {
        bail!("o script '{script}' não existe em {}", cwd.join("package.json").display());
    }
    // O nome vira argumento de `cmd /C`: metacaractere do shell num nome de script é recusado.
    if script.chars().any(|c| c.is_control() || "&|<>^%\"!`$;".contains(c)) {
        bail!("o nome do script '{script}' tem caracteres que o shell interpretaria");
    }
    Ok(pkg.name)
}

/// Lê um cano do processo em pedaços e repassa como texto. Um caractere UTF-8 partido entre
/// dois pedaços espera o resto, em vez de virar `�`.
fn pump<R: Runtime>(mut reader: impl Read, run: Arc<Run>, app: AppHandle<R>) {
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
        run.push(&text);
        let _ = app.emit(events::OUTPUT, OutputEvent { id: lock(&run.info).id, data: &text });
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn start<R: Runtime>(app: &AppHandle<R>, cwd: &Path, script: &str, manager: &str) -> Result<RunInfo> {
    let package = validate(cwd, script, manager)?;
    let mut cmd = build_command(manager, script);
    cmd.current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // Sem terminal o Node desliga as cores; o painel sabe desenhá-las.
        .env("FORCE_COLOR", "1")
        .env_remove("NO_COLOR")
        // Aberto de dentro de outro Claude Code, o app herdaria estas marcações.
        .env_remove("CLAUDECODE");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd.spawn().with_context(|| format!("não consegui iniciar `{manager} run {script}`"))?;
    let (stdout, stderr) = (child.stdout.take().context("sem stdout")?, child.stderr.take().context("sem stderr")?);

    let runs = app.state::<Runs>();
    let id = runs.next.fetch_add(1, Ordering::SeqCst) + 1;
    let info = RunInfo {
        id,
        cwd: cwd.to_string_lossy().into_owned(),
        package,
        script: script.to_string(),
        command: format!("{manager} run {script}"),
        started: now_ms(),
        running: true,
        code: None,
        stopped: false,
    };
    let run = Arc::new(Run { info: Mutex::new(info.clone()), output: Mutex::new(String::new()), pid: child.id() });
    lock(&runs.map).insert(id, run.clone());

    let readers = [
        std::thread::spawn({
            let (run, app) = (run.clone(), app.clone());
            move || pump(stdout, run, app)
        }),
        std::thread::spawn({
            let (run, app) = (run.clone(), app.clone());
            move || pump(stderr, run, app)
        }),
    ];
    let app = app.clone();
    std::thread::Builder::new().name(format!("run-{id}")).spawn(move || {
        let code = child.wait().ok().and_then(|s| s.code());
        // Esvazia os canos antes de anunciar o fim, para a última linha não chegar depois dele.
        for r in readers {
            let _ = r.join();
        }
        let done = {
            let mut i = lock(&run.info);
            i.running = false;
            i.code = code;
            i.clone()
        };
        let _ = app.emit(events::EXIT, done);
    })?;
    Ok(info)
}

/// Mata o processo e os filhos dele.
fn kill_tree(pid: u32) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .creation_flags(CREATE_NO_WINDOW)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(not(windows))]
    {
        let _ = Command::new("kill").arg(pid.to_string()).status();
    }
}

fn stop(run: &Run) {
    {
        let mut i = lock(&run.info);
        if !i.running {
            return;
        }
        i.stopped = true;
    }
    kill_tree(run.pid);
}

/// Para todas as execuções (a janela fechou).
pub fn shutdown_all<R: Runtime>(app: &AppHandle<R>) {
    let Some(runs) = app.try_state::<Runs>() else { return };
    let all: Vec<Arc<Run>> = lock(&runs.map).values().cloned().collect();
    for r in all {
        stop(&r);
    }
}

fn find<R: Runtime>(app: &AppHandle<R>, id: u64) -> Result<Arc<Run>> {
    lock(&app.state::<Runs>().map).get(&id).cloned().with_context(|| format!("execução {id} não existe mais"))
}

// ---------------------------------------------------------------------------------------------
// Comandos
// ---------------------------------------------------------------------------------------------

/// Pacotes (com scripts) de uma pasta.
#[tauri::command(rename_all = "snake_case")]
pub async fn pkg_scripts(root: String) -> CmdResult<Vec<Package>> {
    blocking(move || Ok(scan_packages(&PathBuf::from(root)))).await
}

/// Inicia `<manager> run <script>` em `cwd`. A saída chega em `run-output`.
#[tauri::command(rename_all = "snake_case")]
pub async fn run_start<R: Runtime>(app: AppHandle<R>, cwd: String, script: String, manager: String) -> CmdResult<RunInfo> {
    blocking(move || start(&app, Path::new(&cwd), &script, &manager)).await
}

/// Para uma execução (mata a árvore de processos). O fim chega em `run-exit`.
#[tauri::command(rename_all = "snake_case")]
pub async fn run_stop<R: Runtime>(app: AppHandle<R>, id: u64) -> CmdResult<()> {
    blocking(move || {
        stop(&*find(&app, id)?);
        Ok(())
    })
    .await
}

/// Tira uma execução da lista (parando-a, se ainda estiver rodando).
#[tauri::command(rename_all = "snake_case")]
pub async fn run_remove<R: Runtime>(app: AppHandle<R>, id: u64) -> CmdResult<()> {
    blocking(move || {
        if let Some(run) = lock(&app.state::<Runs>().map).remove(&id) {
            stop(&run);
        }
        Ok(())
    })
    .await
}

/// Execuções conhecidas, com a saída acumulada, da mais antiga para a mais nova.
#[tauri::command(rename_all = "snake_case")]
pub async fn run_list<R: Runtime>(app: AppHandle<R>) -> CmdResult<Vec<RunView>> {
    let runs = app.state::<Runs>();
    let mut out: Vec<RunView> = lock(&runs.map).values().map(|r| RunView { info: lock(&r.info).clone(), output: lock(&r.output).clone() }).collect();
    out.sort_by_key(|r| r.info.id);
    Ok(out)
}

pub fn setup<R: Runtime>(app: &mut tauri::App<R>) -> anyhow::Result<()> {
    app.manage(Runs::default());
    if let Some(w) = app.get_webview_window("main") {
        let handle = app.handle().clone();
        w.on_window_event(move |e| {
            if matches!(e, tauri::WindowEvent::Destroyed) {
                shutdown_all(&handle);
            }
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(p: &Path, text: &str) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    #[test]
    fn finds_packages_and_managers() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        write(&root.join("package.json"), r#"{"name":"portal","scripts":{"start:dev":"nest start --watch","build":"nest build"}}"#);
        write(&root.join("pnpm-lock.yaml"), "");
        write(&root.join("apps/web/package.json"), r#"{"name":"@portal/web","packageManager":"yarn@4.1.0","scripts":{"dev":"vite"}}"#);
        write(&root.join("apps/sem-scripts/package.json"), r#"{"name":"vazio"}"#);
        write(&root.join("node_modules/dep/package.json"), r#"{"name":"dep","scripts":{"x":"y"}}"#);

        let pkgs = scan_packages(root);
        assert_eq!(pkgs.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), vec!["portal", "@portal/web"]);
        assert_eq!((pkgs[0].rel.as_str(), pkgs[0].manager.as_str()), ("", "pnpm"));
        // `packageManager` vence o arquivo de trava da raiz.
        assert_eq!((pkgs[1].rel.as_str(), pkgs[1].manager.as_str()), ("apps/web", "yarn"));
        assert!(pkgs[0].scripts.iter().any(|s| s.name == "start:dev" && s.command == "nest start --watch"));

        assert_eq!(validate(root, "start:dev", "pnpm").unwrap(), "portal");
        assert!(validate(root, "nao-existe", "pnpm").is_err());
        assert!(validate(root, "build", "rm").is_err());
    }

    #[test]
    fn output_buffer_keeps_the_tail() {
        let run = Run {
            info: Mutex::new(RunInfo {
                id: 1,
                cwd: String::new(),
                package: String::new(),
                script: String::new(),
                command: String::new(),
                started: 0,
                running: true,
                code: None,
                stopped: false,
            }),
            output: Mutex::new(String::new()),
            pid: 0,
        };
        let line = format!("{}\n", "ç".repeat(500));
        for _ in 0..(MAX_OUTPUT / line.len() + 50) {
            run.push(&line);
        }
        run.push("fim\n");
        let out = lock(&run.output);
        assert!(out.len() <= MAX_OUTPUT && out.ends_with("fim\n"));
        // O corte cai no começo de uma linha inteira.
        assert!(out.starts_with('ç') && out.lines().next().unwrap().chars().count() == 500);
    }
}

command_group!(pkg_scripts, run_start, run_stop, run_remove, run_list);
