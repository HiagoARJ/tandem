//! Cópia do histórico de projetos de uma conta para outra (nunca move nem sobrescreve).
//!
//! Para cada pasta de `projects/` cujo `cwd` está sob o prefixo, copia:
//! transcrições, subpastas (subagentes, tool-results), `memory/`, `file-history/<sessão>`,
//! linhas do `history.jsonl` e entradas `projects` do `.claude.json`. Opcionalmente também
//! a configuração compartilhada (settings, commands, skills...) e as credenciais de um perfil.

use crate::accounts::{self, read_json, write_json_atomic};
use crate::config::{Account, Config};
use crate::paths::{dir_name_matches_prefix, has_prefix};
use crate::sessions::{top_fields, unescape};
use anyhow::{Context, Result};
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::HashSet;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Copiar settings, commands, skills, agents, CLAUDE.md (só o que faltar no destino).
    pub copy_shared: bool,
    /// Perfil `{creds, account}` do antigo `switch.cjs` para logar sem abrir o navegador.
    pub creds_profile: Option<PathBuf>,
    /// Arquivos de `commands/` que não devem ir (ex.: os antigos `/trabalho` e `/pessoal`).
    pub exclude_commands: Vec<String>,
    /// Reinstalar no destino os plugins habilitados nas settings.
    pub install_plugins: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Action {
    CopyTree {
        what: String,
        src: PathBuf,
        dst: PathBuf,
        files: usize,
        bytes: u64,
    },
    History {
        src: PathBuf,
        dst: PathBuf,
        lines: Vec<String>,
    },
    GlobalJson {
        dst: PathBuf,
        projects: Vec<String>,
        keys: Vec<String>,
    },
    Credentials {
        profile: PathBuf,
    },
    /// `claude plugin marketplace add <source>` (pasta nova não tem marketplaces baixados).
    AddMarketplace {
        name: String,
        source: String,
    },
    InstallPlugin {
        name: String,
    },
}

impl Action {
    pub fn describe(&self) -> String {
        match self {
            Action::CopyTree { what, src, dst, files, bytes } => {
                format!("{what}: {files} arquivo(s), {:.1} MB  {} -> {}", *bytes as f64 / 1_048_576.0, src.display(), dst.display())
            }
            Action::History { lines, dst, .. } => format!("history.jsonl: {} linha(s) -> {}", lines.len(), dst.display()),
            Action::GlobalJson { dst, projects, keys } => {
                format!(".claude.json: {} projeto(s) {:?}, chaves {:?} -> {}", projects.len(), projects, keys, dst.display())
            }
            Action::Credentials { profile } => {
                format!("credenciais do perfil {}", profile.display())
            }
            Action::AddMarketplace { name, source } => {
                format!("registrar marketplace {name} ({source})")
            }
            Action::InstallPlugin { name } => format!("instalar plugin {name}"),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Plan {
    pub from: String,
    pub to: String,
    pub prefix: String,
    pub sessions: Vec<String>,
    pub actions: Vec<Action>,
}

impl Plan {
    /// Total de arquivos e bytes a copiar (só as ações de cópia; as de plugin não têm tamanho).
    pub fn totals(&self) -> (usize, u64) {
        self.actions.iter().fold((0, 0), |(f, b), a| match a {
            Action::CopyTree { files, bytes, .. } => (f + files, b + bytes),
            _ => (f, b),
        })
    }
}

/// Andamento de [`apply_with`]: chamado a cada arquivo copiado e no fim de cada ação.
/// Os contadores `*_done` são acumulados do plano inteiro, para dar uma barra só.
#[derive(Debug, Clone)]
pub struct Progress<'a> {
    /// Ação atual (1 = a primeira) e quantas ações o plano tem.
    pub action: usize,
    pub total_actions: usize,
    /// O que está sendo feito agora, para mostrar ao usuário.
    pub label: &'a str,
    pub files_done: usize,
    pub files_total: usize,
    pub bytes_done: u64,
    pub bytes_total: u64,
}

/// Primeiro `cwd` encontrado num `.jsonl` (lê só até achar).
fn first_cwd(path: &Path) -> Option<String> {
    let reader = BufReader::new(std::fs::File::open(path).ok()?);
    for line in reader.lines().map_while(Result::ok) {
        if let [Some(c)] = top_fields(&line, ["cwd"]) {
            return Some(unescape(c));
        }
    }
    None
}

/// Pastas de `projects/` que pertencem ao prefixo.
pub fn matching_project_dirs(acc: &Account, prefix: &str) -> Vec<PathBuf> {
    let mut out = vec![];
    let Ok(rd) = std::fs::read_dir(acc.projects_dir()) else {
        return out;
    };
    for d in rd.flatten().map(|d| d.path()).filter(|p| p.is_dir()) {
        let jsonls: Vec<PathBuf> =
            std::fs::read_dir(&d).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "jsonl")).collect();
        let cwd = jsonls.iter().find_map(|p| first_cwd(p));
        let name = d.file_name().unwrap_or_default().to_string_lossy().to_string();
        let belongs = match cwd {
            Some(c) => has_prefix(&c, prefix),
            None => dir_name_matches_prefix(&name, prefix),
        };
        if belongs {
            out.push(d);
        }
    }
    out.sort();
    out
}

/// Conta arquivos que faltam no destino (mesmo caminho relativo).
fn missing_files(src: &Path, dst: &Path, exclude: &[String]) -> Vec<(PathBuf, PathBuf, u64)> {
    let mut out = vec![];
    let mut stack = vec![(src.to_path_buf(), dst.to_path_buf())];
    while let Some((s, d)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&s) else {
            continue;
        };
        for e in rd.flatten() {
            let name = e.file_name();
            if exclude.iter().any(|x| x.eq_ignore_ascii_case(&name.to_string_lossy())) {
                continue;
            }
            let (sp, dp) = (e.path(), d.join(&name));
            match e.file_type() {
                Ok(t) if t.is_dir() => stack.push((sp, dp)),
                Ok(t) if t.is_file() => {
                    if !dp.exists() {
                        out.push((sp, dp, e.metadata().map_or(0, |m| m.len())));
                    }
                }
                _ => {}
            }
        }
    }
    out
}

fn tree_action(what: &str, src: &Path, dst: &Path, exclude: &[String]) -> Option<Action> {
    let files = missing_files(src, dst, exclude);
    (!files.is_empty()).then(|| Action::CopyTree {
        what: what.into(),
        src: src.into(),
        dst: dst.into(),
        files: files.len(),
        bytes: files.iter().map(|f| f.2).sum(),
    })
}

const SHARED_FILES: [&str; 4] = ["settings.json", "settings.local.json", "CLAUDE.md", "keybindings.json"];
const SHARED_DIRS: [&str; 4] = ["commands", "skills", "agents", "output-styles"];
// `autoUpdates` fica de fora: o CLI apaga essa chave, e copiá-la quebraria a idempotência.
const GLOBAL_KEYS: [&str; 3] = ["hasCompletedOnboarding", "lastOnboardingVersion", "installMethod"];

pub fn plan(from: &Account, to: &Account, prefix: &str, opt: &Options) -> Result<Plan> {
    anyhow::ensure!(from.id != to.id, "origem e destino são a mesma conta");
    let (fd, td) = (from.dir(), to.dir());
    let mut actions = vec![];
    let mut sessions = vec![];

    // 1. Pastas de projeto (transcrições + subpastas + memory).
    for d in matching_project_dirs(from, prefix) {
        let name = d.file_name().unwrap().to_owned();
        for f in std::fs::read_dir(&d)?.flatten() {
            let p = f.path();
            if p.extension().is_some_and(|e| e == "jsonl") {
                sessions.push(p.file_stem().unwrap().to_string_lossy().to_string());
            }
        }
        if let Some(a) = tree_action("projeto", &d, &td.join("projects").join(&name), &[]) {
            actions.push(a);
        }
    }
    sessions.sort();
    sessions.dedup(); // a mesma sessão pode estar em duas pastas de projeto

    // 2. Checkpoints (rewind) das sessões copiadas.
    for s in &sessions {
        let src = fd.join("file-history").join(s);
        if src.is_dir() {
            if let Some(a) = tree_action("file-history", &src, &td.join("file-history").join(s), &[]) {
                actions.push(a);
            }
        }
    }

    // 3. Histórico de prompts.
    let (hs, hd) = (fd.join("history.jsonl"), td.join("history.jsonl"));
    if hs.is_file() {
        let existing: HashSet<String> = std::fs::read_to_string(&hd).unwrap_or_default().lines().map(String::from).collect();
        let lines: Vec<String> = BufReader::new(std::fs::File::open(&hs)?)
            .lines()
            .map_while(Result::ok)
            .filter(|l| !existing.contains(l))
            .filter(|l| {
                serde_json::from_str::<Value>(l)
                    .ok()
                    .and_then(|v| v.get("project").and_then(Value::as_str).map(|p| has_prefix(p, prefix)))
                    .unwrap_or(false)
            })
            .collect();
        if !lines.is_empty() {
            actions.push(Action::History { src: hs, dst: hd, lines });
        }
    }

    // 4. Estado por projeto e flags de onboarding no `.claude.json`.
    let src_g = read_json(&from.global_json()).unwrap_or(Value::Null);
    let dst_g = read_json(&to.global_json()).unwrap_or(Value::Null);
    let dst_projects = dst_g.get("projects").and_then(Value::as_object);
    let projects: Vec<String> = src_g
        .get("projects")
        .and_then(Value::as_object)
        .map(|m| m.keys().filter(|k| has_prefix(k, prefix)).filter(|k| dst_projects.map_or(true, |d| !d.contains_key(*k))).cloned().collect())
        .unwrap_or_default();
    let keys: Vec<String> = GLOBAL_KEYS.iter().filter(|k| src_g.get(**k).is_some() && dst_g.get(**k).is_none()).map(|k| k.to_string()).collect();
    if !projects.is_empty() || !keys.is_empty() {
        actions.push(Action::GlobalJson { dst: to.global_json(), projects, keys });
    }

    // 5. Configuração compartilhada.
    if opt.copy_shared {
        for f in SHARED_FILES {
            let (s, d) = (fd.join(f), td.join(f));
            if s.is_file() && !d.exists() {
                let bytes = s.metadata().map_or(0, |m| m.len());
                actions.push(Action::CopyTree { what: f.into(), src: s, dst: d, files: 1, bytes });
            }
        }
        for dir in SHARED_DIRS {
            let s = fd.join(dir);
            if s.is_dir() {
                let ex = if dir == "commands" { opt.exclude_commands.clone() } else { vec![] };
                if let Some(a) = tree_action(dir, &s, &td.join(dir), &ex) {
                    actions.push(a);
                }
            }
        }
    }

    // 6. Credenciais de perfil salvo.
    if let Some(p) = &opt.creds_profile {
        if !td.join(".credentials.json").exists() {
            actions.push(Action::Credentials { profile: p.clone() });
        }
    }

    // 7. Plugins habilitados.
    if opt.install_plugins {
        let settings = read_json(&fd.join("settings.json")).unwrap_or(Value::Null);
        let installed = read_json(&td.join("plugins").join("installed_plugins.json")).unwrap_or(Value::Null);
        let known = read_json(&td.join("plugins").join("known_marketplaces.json")).unwrap_or(Value::Null);
        // Marketplaces conhecidos na origem (arquivo do CLI + extraKnownMarketplaces das settings).
        let src_known = read_json(&fd.join("plugins").join("known_marketplaces.json")).unwrap_or(Value::Null);
        let mut markets: Vec<(String, String)> = vec![];
        for m in [src_known.as_object(), settings.get("extraKnownMarketplaces").and_then(Value::as_object)].into_iter().flatten() {
            for (name, v) in m {
                let s = v.get("source").unwrap_or(&Value::Null);
                let source = match s.get("source").and_then(Value::as_str) {
                    Some("github") => s.get("repo").and_then(Value::as_str).map(String::from),
                    Some("git") | Some("url") => s.get("url").and_then(Value::as_str).map(String::from),
                    _ => None,
                };
                if let Some(source) = source {
                    if known.get(name).is_none() && !markets.iter().any(|(n, _)| n == name) {
                        markets.push((name.clone(), source));
                    }
                }
            }
        }
        for (name, source) in markets {
            actions.push(Action::AddMarketplace { name, source });
        }
        if let Some(m) = settings.get("enabledPlugins").and_then(Value::as_object) {
            for (name, on) in m {
                let already = installed.get("plugins").and_then(|p| p.get(name)).is_some();
                if on.as_bool() == Some(true) && !already {
                    actions.push(Action::InstallPlugin { name: name.clone() });
                }
            }
        }
    }

    Ok(Plan { from: from.id.clone(), to: to.id.clone(), prefix: prefix.into(), sessions, actions })
}

/// Copia o que falta. `tick` recebe (arquivos, bytes) a cada arquivo, para o progresso.
fn copy_missing(src: &Path, dst: &Path, exclude: &[String], tick: &mut dyn FnMut(usize, u64)) -> Result<usize> {
    if src.is_file() {
        if dst.exists() {
            return Ok(0);
        }
        std::fs::create_dir_all(dst.parent().unwrap())?;
        let n = std::fs::copy(src, dst).with_context(|| format!("copiando {}", src.display()))?;
        tick(1, n);
        return Ok(1);
    }
    let files = missing_files(src, dst, exclude);
    for (s, d, bytes) in &files {
        std::fs::create_dir_all(d.parent().unwrap())?;
        std::fs::copy(s, d).with_context(|| format!("copiando {}", s.display()))?;
        tick(1, *bytes);
    }
    Ok(files.len())
}

/// Executa o plano. Devolve uma linha de log por ação.
pub fn apply(cfg: &Config, to: &Account, plan: &Plan, opt: &Options) -> Result<Vec<String>> {
    apply_with(cfg, to, plan, opt, &mut |_| {})
}

/// Como [`apply`], mas avisando o andamento (cópias podem passar de centenas de MB).
pub fn apply_with(cfg: &Config, to: &Account, plan: &Plan, opt: &Options, on: &mut dyn FnMut(Progress)) -> Result<Vec<String>> {
    std::fs::create_dir_all(to.dir())?;
    let mut log = vec![];
    let (files_total, bytes_total) = plan.totals();
    let total_actions = plan.actions.len();
    let (mut files_done, mut bytes_done) = (0usize, 0u64);
    for (i, a) in plan.actions.iter().enumerate() {
        let label = a.describe();
        // Avisa antes de começar (ações sem bytes, como instalar plugin, só aparecem aqui).
        on(Progress { action: i + 1, total_actions, label: &label, files_done, files_total, bytes_done, bytes_total });
        apply_action(cfg, to, plan, opt, a, &mut log, &mut |f, b| {
            files_done += f;
            bytes_done += b;
            on(Progress { action: i + 1, total_actions, label: &label, files_done, files_total, bytes_done, bytes_total });
        })?;
    }
    Ok(log)
}

fn apply_action(
    cfg: &Config,
    to: &Account,
    plan: &Plan,
    opt: &Options,
    a: &Action,
    log: &mut Vec<String>,
    tick: &mut dyn FnMut(usize, u64),
) -> Result<()> {
    match a {
        Action::CopyTree { what, src, dst, .. } => {
            let ex = if what == "commands" { opt.exclude_commands.clone() } else { vec![] };
            let n = copy_missing(src, dst, &ex, tick)?;
            log.push(format!("{what}: {n} arquivo(s) copiado(s) -> {}", dst.display()));
        }
        Action::History { dst, lines, .. } => {
            let mut f = std::fs::OpenOptions::new().create(true).append(true).open(dst)?;
            for l in lines {
                writeln!(f, "{l}")?;
            }
            log.push(format!("history.jsonl: +{} linha(s)", lines.len()));
        }
        Action::GlobalJson { dst, projects, keys } => {
            let src_g = read_json(&cfg.account(&plan.from).context("origem")?.global_json())?;
            let mut g = read_json(dst).unwrap_or_else(|_| Value::Object(Map::new()));
            let obj = g.as_object_mut().context(".claude.json destino não é objeto")?;
            for k in keys {
                if let Some(v) = src_g.get(k) {
                    obj.entry(k.clone()).or_insert(v.clone());
                }
            }
            let dp = obj.entry("projects").or_insert_with(|| Value::Object(Map::new()));
            if let (Some(dp), Some(sp)) = (dp.as_object_mut(), src_g.get("projects").and_then(Value::as_object)) {
                for k in projects {
                    if let Some(v) = sp.get(k) {
                        dp.entry(k.clone()).or_insert(v.clone());
                    }
                }
            }
            write_json_atomic(dst, &g)?;
            log.push(format!(".claude.json: {} projeto(s), {} chave(s)", projects.len(), keys.len()));
        }
        Action::Credentials { profile } => {
            for l in accounts::import_switch_profile(to, profile)? {
                log.push(l);
            }
        }
        Action::AddMarketplace { name, source } => {
            let out = accounts::claude_command(cfg, to)?.args(["plugin", "marketplace", "add", source]).output()?;
            log.push(format!("marketplace {name}: {}", if out.status.success() { "ok" } else { "FALHOU" }));
        }
        Action::InstallPlugin { name } => {
            let out = accounts::claude_command(cfg, to)?.args(["plugin", "install", name]).output()?;
            let msg = String::from_utf8_lossy(if out.status.success() { &out.stdout } else { &out.stderr }).trim().to_string();
            log.push(format!("plugin {name}: {} {}", if out.status.success() { "ok" } else { "FALHOU" }, crate::sessions::truncate(&msg, 200)));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_only_matching_and_never_overwrites() {
        let root = tempfile::tempdir().unwrap();
        let (src, dst) = (root.path().join("src"), root.path().join("dst"));
        let mk = |rel: &str, body: &str| {
            let p = src.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, body).unwrap();
        };
        mk("projects/c--W-Trabalho-Portal/s1.jsonl", "{\"type\":\"user\",\"cwd\":\"C:\\\\W\\\\Trabalho\\\\Portal\"}\n");
        mk("projects/c--W-Trabalho-Portal/s1/subagents/a.jsonl", "x");
        mk("projects/c--W-Trabalho-Portal/memory/MEMORY.md", "m");
        mk("projects/c--W-Trabalho-Only-Memory/memory/MEMORY.md", "m");
        mk("projects/c--W-Outro/s2.jsonl", "{\"type\":\"user\",\"cwd\":\"C:\\\\W\\\\Outro\"}\n");
        mk("file-history/s1/f@v1", "fh");
        mk("file-history/s2/f@v1", "fh");
        mk("history.jsonl", "{\"project\":\"C:\\\\W\\\\Trabalho\\\\Portal\",\"display\":\"a\"}\n{\"project\":\"C:\\\\W\\\\Outro\",\"display\":\"b\"}\n");
        mk("commands/trabalho.md", "x");
        mk("commands/util.md", "x");
        mk("settings.json", "{}");
        std::fs::create_dir_all(&dst).unwrap();
        std::fs::write(dst.join("settings.json"), "{\"keep\":true}").unwrap();

        let from = Account { id: "a".into(), name: "a".into(), config_dir: src.to_string_lossy().into(), color: "#000".into(), default_model: None };
        let to = Account { id: "b".into(), name: "b".into(), config_dir: dst.to_string_lossy().into(), color: "#000".into(), default_model: None };
        let mut cfg = Config::default();
        cfg.accounts = vec![from.clone(), to.clone()];
        cfg.default_account = "a".into();
        let opt = Options { copy_shared: true, exclude_commands: vec!["trabalho.md".into()], ..Default::default() };

        let p = plan(&from, &to, r"C:\W\Trabalho", &opt).unwrap();
        assert_eq!(p.sessions, vec!["s1"]);
        apply(&cfg, &to, &p, &opt).unwrap();

        assert!(dst.join("projects/c--W-Trabalho-Portal/s1.jsonl").exists());
        assert!(dst.join("projects/c--W-Trabalho-Portal/s1/subagents/a.jsonl").exists());
        assert!(dst.join("projects/c--W-Trabalho-Only-Memory/memory/MEMORY.md").exists());
        assert!(!dst.join("projects/c--W-Outro").exists());
        assert!(dst.join("file-history/s1/f@v1").exists());
        assert!(!dst.join("file-history/s2").exists());
        let h = std::fs::read_to_string(dst.join("history.jsonl")).unwrap();
        assert_eq!(h.lines().count(), 1);
        assert!(dst.join("commands/util.md").exists() && !dst.join("commands/trabalho.md").exists());
        assert_eq!(std::fs::read_to_string(dst.join("settings.json")).unwrap(), "{\"keep\":true}");
        // origem intacta
        assert!(src.join("projects/c--W-Trabalho-Portal/s1.jsonl").exists());

        // Idempotente: segunda execução não tem nada a fazer.
        let p2 = plan(&from, &to, r"C:\W\Trabalho", &opt).unwrap();
        assert!(p2.actions.is_empty(), "{:?}", p2.actions);
    }

    #[test]
    fn progress_counts_every_file_and_ends_complete() {
        let root = tempfile::tempdir().unwrap();
        let (src, dst) = (root.path().join("src"), root.path().join("dst"));
        let mk = |rel: &str, body: &str| {
            let p = src.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, body).unwrap();
        };
        // 3 arquivos no projeto que casa + 1 fora (não entra na conta).
        mk("projects/c--W-P/s1.jsonl", "{\"type\":\"user\",\"cwd\":\"C:\\\\W\\\\P\"}\n");
        mk("projects/c--W-P/s1/subagents/a.jsonl", "oito..");
        mk("projects/c--W-P/memory/MEMORY.md", "mem");
        mk("projects/c--W-Fora/s9.jsonl", "{\"type\":\"user\",\"cwd\":\"C:\\\\W\\\\Fora\"}\n");

        let from = Account { id: "a".into(), name: "a".into(), config_dir: src.to_string_lossy().into(), color: "#000".into(), default_model: None };
        let to = Account { id: "b".into(), name: "b".into(), config_dir: dst.to_string_lossy().into(), color: "#000".into(), default_model: None };
        let mut cfg = Config::default();
        cfg.accounts = vec![from.clone(), to.clone()];
        cfg.default_account = "a".into();

        let opt = Options::default();
        let p1 = plan(&from, &to, r"C:\W\P", &opt).unwrap();
        let (files_total, bytes_total) = p1.totals();
        assert_eq!(files_total, 3, "{:?}", p1.actions);
        assert!(bytes_total > 0);

        // Uma chamada por arquivo (mais uma por ação, antes de começar).
        let mut seen: Vec<(usize, u64)> = vec![];
        let mut labels: Vec<String> = vec![];
        apply_with(&cfg, &to, &p1, &opt, &mut |p| {
            assert_eq!((p.files_total, p.bytes_total), (files_total, bytes_total), "o total é do plano inteiro");
            assert!(p.action >= 1 && p.action <= p.total_actions);
            labels.push(p.label.to_string());
            seen.push((p.files_done, p.bytes_done));
        })
        .unwrap();

        // Os contadores só crescem e terminam no total.
        assert!(seen.windows(2).all(|w| w[0].0 <= w[1].0 && w[0].1 <= w[1].1), "{seen:?}");
        assert_eq!(seen.last().copied(), Some((files_total, bytes_total)));
        assert!(labels.iter().any(|l| l.contains("projeto")), "{labels:?}");

        // Nada a fazer na segunda vez: nenhum progresso é emitido.
        let p2 = plan(&from, &to, r"C:\W\P", &opt).unwrap();
        let mut n = 0;
        apply_with(&cfg, &to, &p2, &opt, &mut |_| n += 1).unwrap();
        assert_eq!(n, 0);
    }
}
