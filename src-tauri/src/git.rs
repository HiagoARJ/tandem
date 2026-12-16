//! Git do painel "Controle de código" (a coluna da esquerda): descoberta de repositórios, estado,
//! branches, worktrees, histórico e as operações de escrita.
//!
//! Tudo passa pelo `git` do PATH — o mesmo que o usuário usa no terminal —, então credenciais
//! (Git Credential Manager), hooks, `includeIf` e configuração por pasta valem sem nada a mais.
//! Não há biblioteca de git embutida de propósito: uma segunda implementação divergiria do
//! terminal justamente nos casos difíceis (worktree, sparse checkout, LFS).
//!
//! Regras que valem para todas as chamadas ([`run`]):
//! - nunca abre console nem editor e nunca fica esperando senha no terminal
//!   (`GIT_TERMINAL_PROMPT=0`; o Credential Manager, que é gráfico, continua funcionando);
//! - caminhos vão sempre depois de `--` e com `--literal-pathspecs`, para um arquivo chamado
//!   `[id].tsx` não virar padrão de busca;
//! - toda chamada tem prazo, e o processo é morto quando estoura.
//!
//! Este módulo não conhece o Tauri: os comandos ficam em `commands/git.rs`.

use anyhow::{anyhow, bail, Context, Result};
use serde::Serialize;
use std::collections::HashSet;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use tandem_core::paths::norm;

/// `CREATE_NO_WINDOW`: o app é GUI, um `git` filho abriria um console piscando.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Prazo das operações locais (status, commit, checkout...).
const LOCAL: Duration = Duration::from_secs(60);
/// Prazo das operações de rede (fetch, pull, push).
const NETWORK: Duration = Duration::from_secs(300);
/// Acima disso a lista de mudanças é cortada (um `node_modules` sem `.gitignore` tem 50 mil).
const MAX_CHANGES: usize = 3000;
/// Profundidade da busca por repositórios abaixo de uma pasta que não é repositório.
const SCAN_DEPTH: usize = 2;
/// Pastas em que não vale a pena procurar repositórios.
const SKIP_DIRS: &[&str] = &["node_modules", "target", "dist", "build", "vendor", "bin", "obj"];

/// Saída de uma chamada ao `git`.
pub struct Out {
    pub ok: bool,
    pub stdout: String,
    pub stderr: String,
}

impl Out {
    /// Mensagem de erro: o stderr, ou o stdout quando o git escreveu o motivo lá (ex.: commit sem mudanças).
    pub fn message(&self) -> String {
        let e = self.stderr.trim();
        if e.is_empty() {
            self.stdout.trim().to_string()
        } else {
            e.to_string()
        }
    }
}

/// Roda `git <args>` em `repo`. `stdin` é escrito e fechado antes de esperar.
pub fn run(repo: &Path, args: &[&str], stdin: Option<&str>, timeout: Duration) -> Result<Out> {
    if !repo.is_dir() {
        bail!("pasta não existe: {}", repo.display());
    }
    let mut cmd = Command::new("git");
    cmd.args(["-c", "core.quotepath=false", "-c", "color.ui=false", "--literal-pathspecs"])
        .args(args)
        .current_dir(repo)
        .env("GIT_TERMINAL_PROMPT", "0")
        // Status em segundo plano não deve travar o `index.lock` de um git que o usuário rodou no terminal.
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_EDITOR", "true")
        .env("GIT_MERGE_AUTOEDIT", "no");
    exec(cmd, stdin, timeout, &format!("git {}", args.first().copied().unwrap_or("")))
        .context("não consegui executar o git (ele está instalado e no PATH?)")
}

/// Roda um processo sem console, com entrada opcional e prazo. `what` nomeia o comando na
/// mensagem de prazo estourado. Serve ao git e à chamada do Claude que escreve o commit.
pub fn exec(mut cmd: Command, stdin: Option<&str>, timeout: Duration, what: &str) -> Result<Out> {
    cmd.stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() }).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = cmd.spawn()?;
    // Entrada e os dois canos de saída em threads: escrever ou esperar com um cano cheio travaria os dois lados.
    if let (Some(text), Some(mut pipe)) = (stdin.map(str::to_owned), child.stdin.take()) {
        std::thread::spawn(move || {
            let _ = pipe.write_all(text.as_bytes());
        });
    }
    let (mut so, mut se) = (child.stdout.take().context("sem stdout")?, child.stderr.take().context("sem stderr")?);
    let t_out = std::thread::spawn(move || {
        let mut b = vec![];
        let _ = so.read_to_end(&mut b);
        b
    });
    let t_err = std::thread::spawn(move || {
        let mut b = vec![];
        let _ = se.read_to_end(&mut b);
        b
    });
    let started = Instant::now();
    let status = loop {
        match child.try_wait()? {
            Some(s) => break s,
            None if started.elapsed() >= timeout => {
                let _ = child.kill();
                let _ = child.wait();
                bail!("`{what}` não terminou em {}s", timeout.as_secs());
            }
            None => std::thread::sleep(Duration::from_millis(15)),
        }
    };
    let stdout = String::from_utf8_lossy(&t_out.join().unwrap_or_default()).into_owned();
    let stderr = String::from_utf8_lossy(&t_err.join().unwrap_or_default()).into_owned();
    Ok(Out { ok: status.success(), stdout, stderr })
}

/// `git <args>` que precisa dar certo: devolve o stdout, ou o motivo do git como erro.
pub fn git(repo: &Path, args: &[&str]) -> Result<String> {
    checked(run(repo, args, None, LOCAL)?)
}

fn net(repo: &Path, args: &[&str]) -> Result<String> {
    checked(run(repo, args, None, NETWORK)?)
}

fn checked(out: Out) -> Result<String> {
    if out.ok {
        Ok(out.stdout)
    } else {
        Err(anyhow!(out.message()))
    }
}

/// Caminho como o Windows escreve (`\`, sem barra no fim). O git devolve `C:/a/b`.
fn clean(p: &str) -> String {
    let p = p.trim().trim_end_matches(['\\', '/']);
    if cfg!(windows) {
        p.replace('/', "\\")
    } else {
        p.to_string()
    }
}

fn last_segment(path: &str) -> String {
    path.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().filter(|s| !s.is_empty()).unwrap_or(path).to_string()
}

// ---------------------------------------------------------------------------------------------
// Descoberta
// ---------------------------------------------------------------------------------------------

/// Um repositório (ou uma worktree dele) que aparece no painel.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct RepoRef {
    pub path: String,
    pub name: String,
    /// Worktree adicional: caminho do repositório principal.
    pub worktree_of: Option<String>,
}

/// Raiz do repositório que contém `dir` (subindo as pastas até achar um `.git`).
fn find_up(dir: &Path) -> Option<PathBuf> {
    dir.ancestors().find(|d| d.join(".git").exists()).map(Path::to_path_buf)
}

/// Repositórios em subpastas de `dir`, até `depth` níveis. Não entra em repositório achado.
fn scan(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_string();
        if !p.is_dir() || name.starts_with('.') || SKIP_DIRS.contains(&name.as_str()) {
            continue;
        }
        if p.join(".git").exists() {
            out.push(p);
        } else if depth > 1 {
            scan(&p, depth - 1, out);
        }
    }
}

/// Repositórios das pastas `roots`: o que contém cada pasta, ou os que estão logo abaixo dela
/// (uma pasta de trabalho com vários repositórios dentro), mais as worktrees de cada um.
pub fn discover(roots: &[String]) -> Vec<RepoRef> {
    let mut seen = HashSet::new();
    let mut main: Vec<PathBuf> = vec![];
    for root in roots {
        let dir = PathBuf::from(root);
        if !dir.is_dir() {
            continue;
        }
        let mut found = vec![];
        match find_up(&dir) {
            Some(top) => found.push(top),
            None => scan(&dir, SCAN_DEPTH, &mut found),
        }
        found.sort();
        for p in found {
            if seen.insert(norm(&p.to_string_lossy())) {
                main.push(p);
            }
        }
    }
    // Worktrees: um `git worktree list` por repositório, em paralelo.
    let extra: Vec<Vec<Worktree>> = std::thread::scope(|s| {
        let hs: Vec<_> = main.iter().map(|p| s.spawn(move || worktrees(p).unwrap_or_default())).collect();
        hs.into_iter().map(|h| h.join().unwrap_or_default()).collect()
    });
    let mut out = vec![];
    for (p, wts) in main.iter().zip(extra) {
        let path = clean(&p.to_string_lossy());
        // A pasta achada pode ser, ela mesma, uma worktree adicional (o `.git` dela é um arquivo).
        let principal = wts.iter().find(|w| w.main).map(|w| w.path.clone());
        let is_extra = principal.as_ref().is_some_and(|m| norm(m) != norm(&path));
        out.push(RepoRef { name: last_segment(&path), worktree_of: principal.clone().filter(|_| is_extra), path });
        for w in wts.iter().filter(|w| !w.main && !w.bare && !w.prunable) {
            if seen.insert(norm(&w.path)) && Path::new(&w.path).is_dir() {
                out.push(RepoRef { name: last_segment(&w.path), worktree_of: principal.clone(), path: w.path.clone() });
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Estado
// ---------------------------------------------------------------------------------------------

/// Um arquivo alterado. `x` é o estado no índice (preparado) e `y` na pasta de trabalho, com as
/// letras do `git status`: `M` modificado, `A` novo, `D` apagado, `R` renomeado, `.` sem mudança.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Change {
    pub path: String,
    /// Nome antigo, num arquivo renomeado ou copiado.
    pub orig: Option<String>,
    pub x: String,
    pub y: String,
    pub untracked: bool,
    pub conflict: bool,
}

#[derive(Debug, Clone, Serialize, Default, PartialEq)]
pub struct RepoStatus {
    pub path: String,
    pub name: String,
    pub worktree_of: Option<String>,
    /// `None` com o HEAD solto (`detached`) ou num repositório sem commit nenhum.
    pub branch: Option<String>,
    /// Commit atual, abreviado. `None` antes do primeiro commit.
    pub head: Option<String>,
    pub detached: bool,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub has_remote: bool,
    /// Operação pela metade: `merge` | `rebase` | `cherry-pick` | `revert`.
    pub state: Option<String>,
    pub changes: Vec<Change>,
    /// A lista de mudanças foi cortada em [`MAX_CHANGES`].
    pub truncated: bool,
    /// O `git status` falhou (pasta apagada, repositório corrompido): a mensagem do git.
    pub error: Option<String>,
}

#[derive(Debug, Default, PartialEq)]
struct Parsed {
    oid: Option<String>,
    branch: Option<String>,
    detached: bool,
    upstream: Option<String>,
    ahead: u32,
    behind: u32,
    changes: Vec<Change>,
    truncated: bool,
}

/// Interpreta `git status --porcelain=v2 --branch -z`.
fn parse_status(text: &str) -> Parsed {
    let mut p = Parsed::default();
    let mut it = text.split('\0');
    while let Some(rec) = it.next() {
        if rec.is_empty() {
            continue;
        }
        if let Some(h) = rec.strip_prefix("# ") {
            let (k, v) = h.split_once(' ').unwrap_or((h, ""));
            match k {
                "branch.oid" => p.oid = (v != "(initial)").then(|| v.chars().take(8).collect()),
                "branch.head" if v == "(detached)" => p.detached = true,
                "branch.head" => p.branch = Some(v.to_string()),
                "branch.upstream" => p.upstream = Some(v.to_string()),
                "branch.ab" => {
                    for part in v.split(' ') {
                        if let Some(n) = part.strip_prefix('+') {
                            p.ahead = n.parse().unwrap_or(0);
                        } else if let Some(n) = part.strip_prefix('-') {
                            p.behind = n.parse().unwrap_or(0);
                        }
                    }
                }
                _ => {}
            }
            continue;
        }
        // O caminho é sempre o último campo e pode ter espaços: daí o `splitn` com a contagem exata.
        let (kind, rest) = rec.split_once(' ').unwrap_or((rec, ""));
        let change = match kind {
            "1" => {
                let f: Vec<&str> = rest.splitn(8, ' ').collect();
                f.get(7).map(|path| (f[0], path.to_string(), None, false))
            }
            "2" => {
                let f: Vec<&str> = rest.splitn(9, ' ').collect();
                // O nome antigo vem no registro seguinte.
                let orig = it.next().map(str::to_string);
                f.get(8).map(|path| (f[0], path.to_string(), orig, false))
            }
            "u" => {
                let f: Vec<&str> = rest.splitn(10, ' ').collect();
                f.get(9).map(|path| (f[0], path.to_string(), None, true))
            }
            "?" => Some(("??", rest.to_string(), None, false)),
            _ => None,
        };
        let Some((xy, path, orig, conflict)) = change else { continue };
        if p.changes.len() >= MAX_CHANGES {
            p.truncated = true;
            continue;
        }
        let mut c = xy.chars();
        let (x, y) = (c.next().unwrap_or('.'), c.next().unwrap_or('.'));
        p.changes.push(Change { path, orig, x: x.to_string(), y: y.to_string(), untracked: xy == "??", conflict });
    }
    p
}

/// Pasta `.git` de verdade (numa worktree adicional o `.git` é um arquivo que aponta para ela).
fn git_dir(repo: &Path) -> Option<PathBuf> {
    let dot = repo.join(".git");
    if dot.is_dir() {
        return Some(dot);
    }
    let text = std::fs::read_to_string(&dot).ok()?;
    let target = text.lines().find_map(|l| l.strip_prefix("gitdir:"))?.trim();
    let p = PathBuf::from(target);
    Some(if p.is_absolute() { p } else { repo.join(p) })
}

fn pending_state(repo: &Path) -> Option<String> {
    let d = git_dir(repo)?;
    let has = |n: &str| d.join(n).exists();
    let s = if has("rebase-merge") || has("rebase-apply") {
        "rebase"
    } else if has("MERGE_HEAD") {
        "merge"
    } else if has("CHERRY_PICK_HEAD") {
        "cherry-pick"
    } else if has("REVERT_HEAD") {
        "revert"
    } else {
        return None;
    };
    Some(s.to_string())
}

/// Estado de um repositório. Falha do git não é erro: vai em `error`, para o painel mostrar a
/// linha do repositório com o motivo em vez de sumir com ele.
pub fn status(repo: &RepoRef) -> RepoStatus {
    let dir = Path::new(&repo.path);
    let mut st = RepoStatus { path: repo.path.clone(), name: repo.name.clone(), worktree_of: repo.worktree_of.clone(), ..Default::default() };
    match git(dir, &["status", "--porcelain=v2", "--branch", "-z", "--untracked-files=all"]) {
        Ok(text) => {
            let p = parse_status(&text);
            st.head = p.oid;
            st.branch = p.branch;
            st.detached = p.detached;
            st.upstream = p.upstream;
            st.ahead = p.ahead;
            st.behind = p.behind;
            st.changes = p.changes;
            st.truncated = p.truncated;
        }
        Err(e) => {
            st.error = Some(format!("{e:#}"));
            return st;
        }
    }
    st.has_remote = git(dir, &["remote"]).is_ok_and(|r| !r.trim().is_empty());
    st.state = pending_state(dir);
    st
}

/// Descobre os repositórios de `roots` e lê o estado de todos, em paralelo.
pub fn overview(roots: &[String]) -> Vec<RepoStatus> {
    let repos = discover(roots);
    std::thread::scope(|s| {
        let hs: Vec<_> = repos.iter().map(|r| s.spawn(move || status(r))).collect();
        hs.into_iter().filter_map(|h| h.join().ok()).collect()
    })
}

/// Estado de um repositório só (depois de uma ação nele).
pub fn status_of(path: &str) -> RepoStatus {
    let dir = Path::new(path);
    let principal = worktrees(dir).ok().and_then(|w| w.into_iter().find(|w| w.main)).map(|w| w.path);
    let path = clean(path);
    let worktree_of = principal.filter(|m| norm(m) != norm(&path));
    status(&RepoRef { name: last_segment(&path), path, worktree_of })
}

fn has_head(repo: &Path) -> bool {
    run(repo, &["rev-parse", "--verify", "-q", "HEAD"], None, LOCAL).is_ok_and(|o| o.ok)
}

// ---------------------------------------------------------------------------------------------
// Preparar, descartar, commit
// ---------------------------------------------------------------------------------------------

fn with_paths<'a>(head: &[&'a str], paths: &'a [String]) -> Vec<&'a str> {
    let mut a: Vec<&str> = head.to_vec();
    a.push("--");
    a.extend(paths.iter().map(String::as_str));
    a
}

/// Prepara (`git add`) os caminhos; lista vazia = tudo.
pub fn stage(repo: &Path, paths: &[String]) -> Result<()> {
    if paths.is_empty() {
        git(repo, &["add", "-A"])?;
    } else {
        git(repo, &with_paths(&["add", "-A"], paths))?;
    }
    Ok(())
}

/// Tira do índice; lista vazia = tudo. Num repositório sem commit não há `HEAD` para restaurar.
pub fn unstage(repo: &Path, paths: &[String]) -> Result<()> {
    let all = [".".to_string()];
    let paths = if paths.is_empty() { &all[..] } else { paths };
    if has_head(repo) {
        git(repo, &with_paths(&["restore", "--staged"], paths))?;
    } else {
        git(repo, &with_paths(&["rm", "--cached", "-r", "-q"], paths))?;
    }
    Ok(())
}

/// Descarta as mudanças da pasta de trabalho. `tracked` volta ao que está no índice; `untracked`
/// é apagado do disco. **Não tem volta** — quem confirma é a interface.
pub fn discard(repo: &Path, tracked: &[String], untracked: &[String]) -> Result<()> {
    if !tracked.is_empty() {
        git(repo, &with_paths(&["restore", "--worktree"], tracked))?;
    }
    if !untracked.is_empty() {
        git(repo, &with_paths(&["clean", "-f", "-d", "-q"], untracked))?;
    }
    Ok(())
}

/// Commit. `stage_all` prepara tudo antes (o "commit inteligente" do VS Code quando nada está
/// preparado). Com `amend` e mensagem vazia, mantém a mensagem do commit anterior.
pub fn commit(repo: &Path, message: &str, amend: bool, stage_all: bool) -> Result<()> {
    if stage_all {
        git(repo, &["add", "-A"])?;
    }
    let msg = message.trim();
    let mut args = vec!["commit", "--quiet"];
    if amend {
        args.push("--amend");
    }
    let out = if msg.is_empty() {
        if !amend {
            bail!("escreva a mensagem do commit");
        }
        args.push("--no-edit");
        run(repo, &args, None, LOCAL)?
    } else {
        // A mensagem vai pelo stdin: várias linhas e aspas passam sem escapar nada.
        args.extend(["-F", "-"]);
        run(repo, &args, Some(msg), LOCAL)?
    };
    checked(out).map(|_| ())
}

/// Desfaz o último commit, mantendo as mudanças dele preparadas.
pub fn undo_commit(repo: &Path) -> Result<()> {
    git(repo, &["reset", "--soft", "HEAD~1"]).map(|_| ())
}

pub fn stash(repo: &Path, message: Option<&str>) -> Result<()> {
    let mut a = vec!["stash", "push", "--include-untracked"];
    if let Some(m) = message.map(str::trim).filter(|m| !m.is_empty()) {
        a.extend(["-m", m]);
    }
    git(repo, &a).map(|_| ())
}

pub fn stash_pop(repo: &Path) -> Result<()> {
    git(repo, &["stash", "pop"]).map(|_| ())
}

// ---------------------------------------------------------------------------------------------
// Rede
// ---------------------------------------------------------------------------------------------

pub fn fetch(repo: &Path) -> Result<()> {
    net(repo, &["fetch", "--all", "--prune", "--quiet"]).map(|_| ())
}

pub fn pull(repo: &Path) -> Result<()> {
    let out = run(repo, &["pull", "--no-edit"], None, NETWORK)?;
    // Git 2.27+ recusa o pull de branches divergentes sem `pull.rebase`/`pull.ff` configurado.
    // O padrão histórico (e o do VS Code) é o merge.
    if !out.ok && out.stderr.contains("reconcile divergent") {
        return net(repo, &["pull", "--no-edit", "--no-rebase"]).map(|_| ());
    }
    checked(out).map(|_| ())
}

fn default_remote(repo: &Path) -> Result<String> {
    let remotes = git(repo, &["remote"])?;
    let list: Vec<&str> = remotes.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    list.iter().find(|r| **r == "origin").or(list.first()).map(|r| r.to_string()).context("este repositório não tem remoto configurado")
}

fn current_branch(repo: &Path) -> Result<String> {
    let b = git(repo, &["branch", "--show-current"])?.trim().to_string();
    if b.is_empty() {
        bail!("o HEAD está solto (detached): crie uma branch antes");
    }
    Ok(b)
}

/// Envia a branch atual e a liga ao remoto (`push -u`). É o "Publish Branch".
pub fn publish(repo: &Path) -> Result<()> {
    let (remote, branch) = (default_remote(repo)?, current_branch(repo)?);
    net(repo, &["push", "-u", &remote, &branch]).map(|_| ())
}

fn has_upstream(repo: &Path) -> bool {
    run(repo, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"], None, LOCAL).is_ok_and(|o| o.ok)
}

pub fn push(repo: &Path) -> Result<()> {
    if !has_upstream(repo) {
        return publish(repo);
    }
    net(repo, &["push"]).map(|_| ())
}

/// Puxa e envia ("Sync Changes"). Sem branch remota ainda, publica.
pub fn sync(repo: &Path) -> Result<()> {
    if !has_upstream(repo) {
        return publish(repo);
    }
    pull(repo)?;
    net(repo, &["push"]).map(|_| ())
}

// ---------------------------------------------------------------------------------------------
// Branches
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Branch {
    /// Nome curto: `main`, `origin/main`.
    pub name: String,
    pub remote: bool,
    pub current: bool,
    pub sha: String,
    pub upstream: Option<String>,
    /// Posição em relação ao remoto, como o git escreve: `ahead 1, behind 2`, `gone` ou vazio.
    pub track: String,
    /// ISO 8601 do último commit.
    pub date: Option<String>,
    pub subject: String,
    /// Pasta da worktree em que esta branch está em uso, se houver.
    pub worktree: Option<String>,
}

const BRANCH_FMT: &str = "--format=%(refname)%1f%(refname:short)%1f%(objectname:short)%1f%(upstream:short)%1f%(upstream:track,nobracket)%1f%(committerdate:iso-strict)%1f%(HEAD)%1f%(worktreepath)%1f%(subject)";

fn parse_branches(text: &str) -> Vec<Branch> {
    let some = |s: &str| (!s.is_empty()).then(|| s.to_string());
    text.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.splitn(9, '\x1f').collect();
            if f.len() < 9 || f[0].ends_with("/HEAD") {
                return None;
            }
            Some(Branch {
                name: f[1].to_string(),
                remote: f[0].starts_with("refs/remotes/"),
                current: f[6] == "*",
                sha: f[2].to_string(),
                upstream: some(f[3]),
                track: f[4].to_string(),
                date: some(f[5]),
                worktree: some(f[7]).map(|p| clean(&p)),
                subject: f[8].to_string(),
            })
        })
        .collect()
}

/// Branches locais e remotas, da mais recente para a mais antiga.
pub fn branches(repo: &Path) -> Result<Vec<Branch>> {
    Ok(parse_branches(&git(repo, &["for-each-ref", "--sort=-committerdate", BRANCH_FMT, "refs/heads", "refs/remotes"])?))
}

/// Troca de branch. Para uma remota (`origin/x`) usa a local `x` se existir; senão cria `x`
/// acompanhando a remota — é o que o seletor do VS Code faz.
pub fn checkout(repo: &Path, name: &str, remote: bool) -> Result<()> {
    if !remote {
        return git(repo, &["switch", name]).map(|_| ());
    }
    let local = name.split_once('/').map(|(_, b)| b).unwrap_or(name);
    let exists = run(repo, &["rev-parse", "--verify", "-q", &format!("refs/heads/{local}")], None, LOCAL).is_ok_and(|o| o.ok);
    if exists {
        git(repo, &["switch", local]).map(|_| ())
    } else {
        git(repo, &["switch", "--track", name]).map(|_| ())
    }
}

/// Vai para um commit qualquer (HEAD solto).
pub fn checkout_detached(repo: &Path, rev: &str) -> Result<()> {
    git(repo, &["switch", "--detach", rev]).map(|_| ())
}

pub fn create_branch(repo: &Path, name: &str, from: Option<&str>, switch: bool) -> Result<()> {
    let name = name.trim();
    if name.is_empty() {
        bail!("dê um nome à branch");
    }
    let mut a = if switch { vec!["switch", "-c", name] } else { vec!["branch", name] };
    if let Some(f) = from.map(str::trim).filter(|f| !f.is_empty()) {
        a.push(f);
    }
    git(repo, &a).map(|_| ())
}

pub fn delete_branch(repo: &Path, name: &str, force: bool) -> Result<()> {
    git(repo, &["branch", if force { "-D" } else { "-d" }, name]).map(|_| ())
}

pub fn rename_branch(repo: &Path, old: &str, new: &str) -> Result<()> {
    git(repo, &["branch", "-m", old, new.trim()]).map(|_| ())
}

pub fn merge(repo: &Path, name: &str) -> Result<()> {
    git(repo, &["merge", "--no-edit", name]).map(|_| ())
}

// ---------------------------------------------------------------------------------------------
// Worktrees
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Default, PartialEq)]
pub struct Worktree {
    pub path: String,
    pub head: Option<String>,
    pub branch: Option<String>,
    /// A primeira da lista: o repositório principal.
    pub main: bool,
    pub bare: bool,
    pub detached: bool,
    pub locked: bool,
    /// A pasta sumiu do disco (o `git worktree prune` limparia o registro).
    pub prunable: bool,
}

fn parse_worktrees(text: &str) -> Vec<Worktree> {
    let mut out: Vec<Worktree> = vec![];
    for line in text.lines() {
        let (k, v) = line.split_once(' ').unwrap_or((line, ""));
        if k == "worktree" {
            out.push(Worktree { path: clean(v), main: out.is_empty(), ..Default::default() });
            continue;
        }
        let Some(w) = out.last_mut() else { continue };
        match k {
            "HEAD" => w.head = Some(v.chars().take(8).collect()),
            "branch" => w.branch = Some(v.trim_start_matches("refs/heads/").to_string()),
            "bare" => w.bare = true,
            "detached" => w.detached = true,
            "locked" => w.locked = true,
            "prunable" => w.prunable = true,
            _ => {}
        }
    }
    out
}

pub fn worktrees(repo: &Path) -> Result<Vec<Worktree>> {
    Ok(parse_worktrees(&git(repo, &["worktree", "list", "--porcelain"])?))
}

/// Cria uma worktree em `path`. `new_branch`: cria a branch `branch` (a partir de `from`, ou do
/// HEAD); senão faz checkout da branch existente `branch`.
pub fn worktree_add(repo: &Path, path: &str, branch: &str, new_branch: bool, from: Option<&str>) -> Result<()> {
    let (path, branch) = (path.trim(), branch.trim());
    if path.is_empty() || branch.is_empty() {
        bail!("informe a pasta e a branch da worktree");
    }
    let mut a = vec!["worktree", "add"];
    if new_branch {
        a.extend(["-b", branch, path]);
        if let Some(f) = from.map(str::trim).filter(|f| !f.is_empty()) {
            a.push(f);
        }
    } else {
        a.extend([path, branch]);
    }
    git(repo, &a).map(|_| ())
}

pub fn worktree_remove(repo: &Path, path: &str, force: bool) -> Result<()> {
    let mut a = vec!["worktree", "remove"];
    if force {
        a.push("--force");
    }
    a.push(path);
    git(repo, &a)?;
    let _ = git(repo, &["worktree", "prune"]);
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Histórico
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Commit {
    pub hash: String,
    pub parents: Vec<String>,
    pub author: String,
    /// ISO 8601.
    pub date: String,
    /// Decorações: `HEAD -> main`, `origin/main`, `tag: v1`.
    pub refs: Vec<String>,
    pub subject: String,
}

fn parse_log(text: &str) -> Vec<Commit> {
    text.split('\x1e')
        .filter_map(|rec| {
            let f: Vec<&str> = rec.trim_matches(['\n', '\r']).splitn(6, '\x1f').collect();
            if f.len() < 6 {
                return None;
            }
            Some(Commit {
                hash: f[0].to_string(),
                parents: f[1].split(' ').filter(|p| !p.is_empty()).map(str::to_string).collect(),
                author: f[2].to_string(),
                date: f[3].to_string(),
                refs: f[4].split(", ").filter(|r| !r.is_empty()).map(str::to_string).collect(),
                subject: f[5].to_string(),
            })
        })
        .collect()
}

/// Últimos commits. `all`: de todas as branches; senão, da atual e da remota que ela acompanha
/// (assim os commits que faltam puxar aparecem acima do HEAD).
pub fn log(repo: &Path, all: bool, limit: u32) -> Result<Vec<Commit>> {
    if !has_head(repo) {
        return Ok(vec![]);
    }
    let n = format!("-n{}", limit.clamp(1, 2000));
    let mut a = vec!["log", "--date-order", n.as_str(), "--format=%H%x1f%P%x1f%an%x1f%aI%x1f%D%x1f%s%x1e"];
    if all {
        a.push("--all");
    } else {
        a.push("HEAD");
        if has_upstream(repo) {
            a.push("@{u}");
        }
    }
    Ok(parse_log(&git(repo, &a)?))
}

/// Texto do patch de um arquivo (unified diff). `staged`: índice x HEAD; senão pasta x índice.
pub fn diff_file(repo: &Path, path: &str, staged: bool) -> Result<String> {
    let paths = [path.to_string()];
    let head: &[&str] = if staged { &["diff", "--cached", "-M"] } else { &["diff", "-M"] };
    git(repo, &with_paths(head, &paths))
}

/// Patch de um commit (todos os arquivos).
pub fn show_patch(repo: &Path, hash: &str) -> Result<String> {
    git(repo, &["show", "--format=", "--patch", "-M", hash])
}

/// Mensagem completa de um commit.
pub fn show_message(repo: &Path, hash: &str) -> Result<String> {
    Ok(git(repo, &["show", "-s", "--format=%B", hash])?.trim().to_string())
}

/// Material para a IA escrever a mensagem do commit: o que vai entrar nele e como o repositório
/// costuma escrever. Usa o que está preparado; sem nada preparado, todas as mudanças (é o que o
/// commit vai levar, ver [`commit`] com `stage_all`).
pub struct CommitContext {
    pub diff: String,
    /// Arquivos novos ainda não rastreados (não aparecem no diff).
    pub untracked: Vec<String>,
    /// Títulos dos últimos commits, para a IA seguir idioma e convenção.
    pub recent: Vec<String>,
}

pub fn commit_context(repo: &Path) -> Result<CommitContext> {
    let staged = git(repo, &["diff", "--cached", "-M", "--stat", "--patch"])?;
    let (diff, untracked) = if staged.trim().is_empty() {
        let d = if has_head(repo) { git(repo, &["diff", "HEAD", "-M", "--stat", "--patch"])? } else { String::new() };
        let u = git(repo, &["ls-files", "--others", "--exclude-standard"])?;
        (d, u.lines().map(str::to_string).filter(|l| !l.is_empty()).collect())
    } else {
        (staged, vec![])
    };
    let recent = git(repo, &["log", "-n12", "--format=%s"]).unwrap_or_default().lines().map(str::to_string).collect();
    Ok(CommitContext { diff, untracked, recent })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn porcelain_v2() {
        let text = [
            "# branch.oid 1234567890abcdef",
            "# branch.head feat/x",
            "# branch.upstream origin/feat/x",
            "# branch.ab +2 -10",
            "1 .M N... 100644 100644 100644 aaa bbb src/a b.ts",
            "1 A. N... 000000 100644 100644 aaa bbb novo.ts",
            "2 R. N... 100644 100644 100644 aaa bbb R100 depois.ts",
            "antes.ts",
            "u UU N... 100644 100644 100644 100644 a b c conflito.ts",
            "? solto.txt",
            "",
        ]
        .join("\0");
        let p = parse_status(&text);
        assert_eq!(p.branch.as_deref(), Some("feat/x"));
        assert_eq!(p.oid.as_deref(), Some("12345678"));
        assert_eq!((p.ahead, p.behind), (2, 10));
        assert_eq!(p.upstream.as_deref(), Some("origin/feat/x"));
        let by = |n: &str| p.changes.iter().find(|c| c.path == n).unwrap_or_else(|| panic!("{n} ausente: {:?}", p.changes));
        // Caminho com espaço fica inteiro.
        assert_eq!((by("src/a b.ts").x.as_str(), by("src/a b.ts").y.as_str()), (".", "M"));
        assert_eq!(by("novo.ts").x, "A");
        assert_eq!(by("depois.ts").orig.as_deref(), Some("antes.ts"));
        assert!(by("conflito.ts").conflict);
        assert!(by("solto.txt").untracked);
        assert_eq!(p.changes.len(), 5);
    }

    #[test]
    fn initial_and_detached() {
        let p = parse_status("# branch.oid (initial)\0# branch.head main\0");
        assert!(p.oid.is_none() && p.branch.as_deref() == Some("main") && !p.detached);
        let d = parse_status("# branch.oid abcdef0123\0# branch.head (detached)\0");
        assert!(d.detached && d.branch.is_none());
    }

    #[test]
    fn worktree_list() {
        let w = parse_worktrees(
            "worktree C:/r/main\nHEAD abcdef0123456\nbranch refs/heads/main\n\nworktree C:/r/wt\nHEAD 1111111111\ndetached\nlocked motivo\n",
        );
        assert_eq!(w.len(), 2);
        assert!(w[0].main && w[0].branch.as_deref() == Some("main"));
        assert!(!w[1].main && w[1].detached && w[1].locked && w[1].branch.is_none());
        if cfg!(windows) {
            assert_eq!(w[1].path, r"C:\r\wt");
        }
    }

    #[test]
    fn log_records() {
        let c = parse_log("h1\x1fp1 p2\x1fAna\x1f2026-11-01T10:00:00-03:00\x1fHEAD -> main, origin/main\x1ftítulo: com | barra\x1e\nh2\x1f\x1fBia\x1f2026-10-01T10:00:00Z\x1f\x1fprimeiro\x1e\n");
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].parents, vec!["p1", "p2"]);
        assert_eq!(c[0].refs, vec!["HEAD -> main", "origin/main"]);
        assert!(c[1].parents.is_empty() && c[1].refs.is_empty());
    }

    /// Roda o git de verdade numa pasta temporária: é o que pega erro de argumento.
    #[test]
    fn real_repository_flow() {
        let tmp = tempfile::tempdir().unwrap();
        let work = tmp.path().join("ws");
        let repo = work.join("Projeto.Api");
        std::fs::create_dir_all(&repo).unwrap();
        if git(&repo, &["init", "-q", "-b", "main"]).is_err() {
            return; // sem git na máquina de teste
        }
        for (k, v) in [("user.name", "Teste"), ("user.email", "t@t"), ("commit.gpgsign", "false")] {
            git(&repo, &["config", k, v]).unwrap();
        }
        std::fs::write(repo.join("a.txt"), "um\n").unwrap();
        std::fs::write(repo.join("[id].tsx"), "x\n").unwrap();

        // A pasta de trabalho não é repositório: acha o que está dentro dela.
        let found = discover(&[work.to_string_lossy().into_owned()]);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].name, "Projeto.Api");
        // Uma subpasta do repositório leva ao mesmo repositório.
        std::fs::create_dir_all(repo.join("src")).unwrap();
        assert_eq!(discover(&[repo.join("src").to_string_lossy().into_owned()])[0].path, found[0].path);

        let st = status(&found[0]);
        assert!(st.error.is_none(), "{:?}", st.error);
        assert_eq!(st.branch.as_deref(), Some("main"));
        assert!(st.head.is_none() && st.changes.len() == 2 && st.changes.iter().all(|c| c.untracked));

        // Colchetes no nome não viram padrão de busca.
        stage(&repo, &["[id].tsx".to_string()]).unwrap();
        let st = status(&found[0]);
        assert_eq!(st.changes.iter().filter(|c| c.x == "A").count(), 1);
        unstage(&repo, &["[id].tsx".to_string()]).unwrap();
        assert!(status(&found[0]).changes.iter().all(|c| c.untracked));

        assert!(commit(&repo, "", false, true).is_err(), "mensagem vazia é recusada");
        commit(&repo, "primeiro\n\ncorpo com \"aspas\"", false, true).unwrap();
        assert!(status(&found[0]).changes.is_empty());
        assert_eq!(show_message(&repo, "HEAD").unwrap(), "primeiro\n\ncorpo com \"aspas\"");

        // Branch nova, mudança, diff e descarte.
        create_branch(&repo, "feat/x", None, true).unwrap();
        std::fs::write(repo.join("a.txt"), "um\ndois\n").unwrap();
        std::fs::write(repo.join("lixo.txt"), "z").unwrap();
        assert!(diff_file(&repo, "a.txt", false).unwrap().contains("+dois"));
        let ctx = commit_context(&repo).unwrap();
        assert!(ctx.diff.contains("+dois") && ctx.untracked == vec!["lixo.txt"] && ctx.recent == vec!["primeiro"]);
        discard(&repo, &["a.txt".to_string()], &["lixo.txt".to_string()]).unwrap();
        assert!(status(&found[0]).changes.is_empty() && !repo.join("lixo.txt").exists());

        let bs = branches(&repo).unwrap();
        assert_eq!(bs.len(), 2);
        assert!(bs.iter().any(|b| b.name == "feat/x" && b.current && !b.remote));
        checkout(&repo, "main", false).unwrap();
        delete_branch(&repo, "feat/x", false).unwrap();

        // Worktree: aparece na descoberta, ligada ao repositório principal.
        let wt = work.join("Projeto.Api.wt");
        worktree_add(&repo, &wt.to_string_lossy(), "feat/wt", true, None).unwrap();
        let found = discover(&[work.to_string_lossy().into_owned()]);
        assert_eq!(found.len(), 2, "{found:?}");
        let extra = found.iter().find(|r| r.worktree_of.is_some()).expect("worktree");
        assert_eq!(norm(extra.worktree_of.as_deref().unwrap()), norm(&repo.to_string_lossy()));
        assert_eq!(status(extra).branch.as_deref(), Some("feat/wt"));
        assert_eq!(status_of(&wt.to_string_lossy()).worktree_of, extra.worktree_of);
        worktree_remove(&repo, &wt.to_string_lossy(), false).unwrap();
        assert_eq!(worktrees(&repo).unwrap().len(), 1);

        let l = log(&repo, true, 50).unwrap();
        assert_eq!(l.len(), 1);
        assert!(l[0].refs.iter().any(|r| r.contains("main")));
        undo_commit(&repo).unwrap_err(); // não há commit anterior ao primeiro
    }
}
