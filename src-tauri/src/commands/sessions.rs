//! Comandos da sidebar e da leitura de conversas: árvore contas -> projetos -> conversas,
//! transcrição renderizada, renomear/fixar/arquivar (tabela `session_ui`) e utilitários
//! (CSS do realce, abrir link/pasta). Também inicia o watcher de `projects/`.

use crate::error::{fail, CmdResult};
use crate::projects::{self, AccountTree, SessionUi};
use crate::state::{self, blocking, events};
use crate::transcript::{self, Transcript};
use crate::watcher::SessionsChanged;
use anyhow::{bail, Context};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use tandem_core::migrate;
use tandem_core::paths;
use tandem_core::sessions;
use tauri::{AppHandle, Emitter, Runtime};

/// Contas -> projetos -> conversas. `account`: só essa conta (padrão: todas).
#[tauri::command(rename_all = "snake_case")]
pub async fn list_projects<R: Runtime>(app: AppHandle<R>, account: Option<String>) -> CmdResult<Vec<AccountTree>> {
    blocking(move || {
        let cfg = state::config(&app);
        state::with_store(&app, |store| projects::build_tree(&cfg, store, account.as_deref()))
    })
    .await
}

/// Garante que o caminho é um `.jsonl` dentro de `projects/` de alguma conta configurada.
pub(crate) fn checked_transcript_path<R: Runtime>(app: &AppHandle<R>, path: &str) -> anyhow::Result<PathBuf> {
    let p = PathBuf::from(path);
    let cfg = state::config(app);
    let inside = cfg.accounts.iter().any(|a| paths::has_prefix(path, &a.projects_dir().to_string_lossy()));
    if !inside || p.extension().map_or(true, |e| e != "jsonl") || path.contains("..") {
        anyhow::bail!("caminho fora das pastas de conversa das contas: {path}");
    }
    Ok(p)
}

/// O `.jsonl` é de um sub-agente (`projects/<proj>/<sessionId>/subagents/agent-*.jsonl`)?
/// Nesses arquivos **todas** as linhas são `isSidechain`, então a transcrição precisa incluí-las.
fn is_subagent_file(p: &Path) -> bool {
    p.parent().and_then(|d| d.file_name()).is_some_and(|n| n == "subagents")
}

/// Transcrição pronta para exibir (markdown já em HTML, ferramentas com resultado acoplado).
/// Transcrições de sub-agente são detectadas pela pasta e mostram as linhas `isSidechain`.
#[tauri::command(rename_all = "snake_case")]
pub async fn load_transcript<R: Runtime>(app: AppHandle<R>, path: String) -> CmdResult<Transcript> {
    blocking(move || {
        let p = checked_transcript_path(&app, &path)?;
        let lines = sessions::load_transcript(&p).with_context(|| format!("lendo {}", p.display()))?;
        Ok(transcript::build_with(&lines, is_subagent_file(&p)))
    })
    .await
}

// ---------- Sub-agentes (ferramenta `Task`) ----------

/// Um sub-agente gravado ao lado da conversa, em `<sessionId>/subagents/`.
#[derive(Debug, Clone, Serialize)]
pub struct SubagentInfo {
    pub agent_id: String,
    /// `tool_use_id` da chamada `Task`, que liga o card da ferramenta a esta transcrição.
    pub tool_use_id: String,
    pub agent_type: String,
    pub description: String,
    pub path: String,
    pub finished: bool,
    pub messages: u32,
    pub size: u64,
}

/// Sub-agentes de uma conversa. `session_path`: o `.jsonl` da conversa principal.
/// Lista vazia quando a conversa não tem sub-agentes (ou a pasta ainda não existe).
#[tauri::command(rename_all = "snake_case")]
pub async fn list_subagents<R: Runtime>(app: AppHandle<R>, session_path: String) -> CmdResult<Vec<SubagentInfo>> {
    blocking(move || {
        let p = checked_transcript_path(&app, &session_path)?;
        // `.../<proj>/<sessionId>.jsonl` -> `.../<proj>/<sessionId>/subagents`
        let dir = p.with_extension("").join("subagents");
        let Ok(rd) = std::fs::read_dir(&dir) else { return Ok(vec![]) };
        let mut out = vec![];
        for f in rd.flatten().map(|e| e.path()) {
            if f.extension().is_none_or(|e| e != "jsonl") {
                continue;
            }
            let stem = f.file_stem().unwrap_or_default().to_string_lossy().to_string();
            // O sidecar `<agente>.meta.json` traz agentType, description e o toolUseId.
            let meta = tandem_core::accounts::read_json(&f.with_extension("meta.json")).unwrap_or(serde_json::Value::Null);
            let s = |k: &str| meta.get(k).and_then(|v| v.as_str()).unwrap_or("").to_string();
            let size = std::fs::metadata(&f).map(|m| m.len()).unwrap_or(0);
            out.push(SubagentInfo {
                agent_id: stem.strip_prefix("agent-").unwrap_or(&stem).to_string(),
                tool_use_id: s("toolUseId"),
                agent_type: s("agentType"),
                description: s("description"),
                messages: sessions::count_lines(&f),
                finished: meta.get("finished").and_then(|v| v.as_bool()).unwrap_or(false),
                path: f.to_string_lossy().into_owned(),
                size,
            });
        }
        out.sort_by(|a, b| a.agent_id.cmp(&b.agent_id));
        Ok(out)
    })
    .await
}

fn update_ui<R: Runtime>(app: AppHandle<R>, account: String, session: String, f: impl FnOnce(&mut SessionUi)) -> anyhow::Result<()> {
    state::with_store(&app, |store| {
        let mut ui = projects::get_ui(store, &account, &session)?;
        f(&mut ui);
        projects::set_ui(store, &account, &session, &ui)
    })?;
    let _ = app.emit(events::SESSIONS_CHANGED, SessionsChanged { accounts: vec![account], paths: vec![] });
    Ok(())
}

/// Renomeia a conversa no app (não altera o `.jsonl`). `title: null` ou vazio volta ao título original.
#[tauri::command(rename_all = "snake_case")]
pub async fn rename_session<R: Runtime>(app: AppHandle<R>, account: String, session: String, title: Option<String>) -> CmdResult<()> {
    let title = title.map(|t| t.trim().to_string()).filter(|t| !t.is_empty());
    blocking(move || update_ui(app, account, session, |u| u.title = title)).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn pin_session<R: Runtime>(app: AppHandle<R>, account: String, session: String, pinned: bool) -> CmdResult<()> {
    blocking(move || update_ui(app, account, session, |u| u.pinned = pinned)).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn archive_session<R: Runtime>(app: AppHandle<R>, account: String, session: String, archived: bool) -> CmdResult<()> {
    blocking(move || update_ui(app, account, session, |u| u.archived = archived)).await
}

/// CSS das classes `sy-*` do realce de código (claro + escuro). A UI injeta num `<style>`.
#[tauri::command(rename_all = "snake_case")]
pub async fn syntax_css() -> CmdResult<String> {
    blocking(|| Ok(crate::render::syntax_css())).await
}

/// Abre um link http(s)/mailto no navegador padrão.
#[tauri::command(rename_all = "snake_case")]
pub async fn open_url(url: String) -> CmdResult<()> {
    let u = url.trim().to_ascii_lowercase();
    if !(u.starts_with("http://") || u.starts_with("https://") || u.starts_with("mailto:")) {
        return Err(fail("só links http(s) ou mailto"));
    }
    #[cfg(windows)]
    std::process::Command::new("rundll32").args(["url.dll,FileProtocolHandler", url.trim()]).spawn()?;
    Ok(())
}

/// Abre uma pasta existente no Explorer (ex.: pasta da conta ou do projeto).
#[tauri::command(rename_all = "snake_case")]
pub async fn reveal_path(path: String) -> CmdResult<()> {
    let p = PathBuf::from(&path);
    if !p.is_dir() {
        return Err(fail(format!("pasta não existe: {path}")));
    }
    #[cfg(windows)]
    std::process::Command::new("explorer").arg(&p).spawn()?;
    Ok(())
}

// ---------- "Abrir pasta": projetos sem conversa ainda ----------

/// Pasta escolhida, já com a conta que as regras indicam (o usuário ainda pode trocar).
#[derive(Debug, Clone, Serialize)]
pub struct PickedFolder {
    pub path: String,
    pub name: String,
    pub account: String,
    /// `override` | `rule:<prefixo>` | `default`.
    pub reason: String,
    /// Já está na lista de pastas abertas, ou alguma conta já tem conversa nela (ou abaixo dela).
    pub known: bool,
}

/// Normaliza a pasta escolhida e diz qual conta a dona dela (sem salvar nada).
fn picked(cfg: &tandem_core::config::Config, dir: &Path) -> anyhow::Result<PickedFolder> {
    // Caminho absoluto e sem `.`/`..`, para casar com o `cwd` que o CLI grava nos `.jsonl`.
    // O `\\?\` que o `canonicalize` põe no Windows é removido, senão nada mais casa.
    let dir = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    let path = dir.to_string_lossy().trim_start_matches(r"\\?\").trim_end_matches(['\\', '/']).to_string();
    if !PathBuf::from(&path).is_dir() {
        bail!("pasta não existe: {path}");
    }
    // "Conhecida" = já está na lista ou alguma conta tem conversa dessa pasta. A checagem lê
    // só a primeira linha de um `.jsonl` por pasta de projeto (não varre as transcrições).
    let known = cfg.has_folder(&path) || cfg.accounts.iter().any(|a| !migrate::matching_project_dirs(a, &path).is_empty());
    Ok(PickedFolder {
        name: PathBuf::from(&path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.clone()),
        account: cfg.account_for(&path).id.clone(),
        reason: cfg.account_reason(&path),
        known,
        path,
    })
}

/// Abre o seletor nativo de pasta do Windows. `null` = o usuário cancelou.
/// A pasta ainda **não** é salva: quem salva é [`open_folder`], depois da confirmação da conta.
#[tauri::command(rename_all = "snake_case")]
pub async fn pick_folder<R: Runtime>(app: AppHandle<R>, start_in: Option<String>) -> CmdResult<Option<PickedFolder>> {
    blocking(move || {
        use tauri_plugin_dialog::DialogExt;
        let mut d = app.dialog().file().set_title("Escolha a pasta do projeto");
        if let Some(s) = start_in.map(PathBuf::from).filter(|p| p.is_dir()) {
            d = d.set_directory(s);
        }
        // `blocking_*` só pode rodar fora da thread principal: estamos dentro de `blocking`.
        match d.blocking_pick_folder() {
            Some(f) => picked(&state::config(&app), &f.into_path()?).map(Some),
            None => Ok(None),
        }
    })
    .await
}

/// Guarda a pasta na config (volta na próxima abertura) e, se `account` for diferente do que
/// as regras indicam, grava o override do projeto. Devolve a pasta já com a conta final.
#[tauri::command(rename_all = "snake_case")]
pub async fn open_folder<R: Runtime>(app: AppHandle<R>, path: String, account: Option<String>) -> CmdResult<PickedFolder> {
    blocking(move || {
        let info = picked(&state::config(&app), &PathBuf::from(path.trim()))?;
        let accounts: Vec<String> = state::mutate_config(&app, |cfg| {
            cfg.add_folder(&info.path);
            if let Some(a) = account.as_deref().filter(|a| *a != cfg.account_for(&info.path).id) {
                if cfg.account(a).is_none() {
                    bail!("conta '{a}' não existe");
                }
                cfg.overrides.retain(|p, _| paths::norm(p) != paths::norm(&info.path));
                cfg.overrides.insert(info.path.clone(), a.to_string());
            }
            Ok(cfg.accounts.iter().map(|a| a.id.clone()).collect())
        })?;
        // A árvore muda (projeto novo): avisa a sidebar.
        let _ = app.emit(events::SESSIONS_CHANGED, SessionsChanged { accounts, paths: vec![] });
        // Relê com a config já salva, para devolver a conta final (com override, se houver).
        picked(&state::config(&app), &PathBuf::from(&info.path))
    })
    .await
}

/// Tira a pasta da lista de abertas à mão. As conversas dela continuam na sidebar.
#[tauri::command(rename_all = "snake_case")]
pub async fn forget_folder<R: Runtime>(app: AppHandle<R>, path: String) -> CmdResult<()> {
    blocking(move || {
        let accounts: Vec<String> = state::mutate_config(&app, |cfg| {
            if !cfg.remove_folder(&path) {
                bail!("a pasta não está na lista: {path}");
            }
            Ok(cfg.accounts.iter().map(|a| a.id.clone()).collect())
        })?;
        let _ = app.emit(events::SESSIONS_CHANGED, SessionsChanged { accounts, paths: vec![] });
        Ok(())
    })
    .await
}

// ---------- Copiar o histórico de um projeto para outra conta ----------

/// Resumo do que `tandem_core::migrate` faria (uma linha por `Action::describe()`).
#[derive(Debug, Clone, Serialize)]
pub struct CopyPlanView {
    pub from: String,
    pub to: String,
    pub project: String,
    pub sessions: Vec<String>,
    pub actions: Vec<String>,
    pub files: usize,
    pub bytes: u64,
    /// O destino já tem conversa dessa pasta (a cópia nunca sobrescreve, só completa).
    pub already_there: bool,
}

/// Andamento de uma cópia (evento `migrate-progress`).
#[derive(Debug, Clone, Serialize)]
pub struct MigrateProgress {
    pub job: String,
    pub action: usize,
    pub total_actions: usize,
    pub label: String,
    pub files_done: usize,
    pub files_total: usize,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub done: bool,
}

/// Monta o plano de cópia das duas contas (`from` -> `to`) para a pasta `project`.
fn copy_plan(cfg: &tandem_core::config::Config, from: &str, to: &str, project: &str) -> anyhow::Result<(migrate::Plan, CopyPlanView)> {
    let src = cfg.account(from).with_context(|| format!("conta de origem '{from}' não existe"))?;
    let dst = cfg.account(to).with_context(|| format!("conta de destino '{to}' não existe"))?;
    let project = project.trim().trim_end_matches(['\\', '/']);
    if project.is_empty() {
        bail!("informe a pasta do projeto");
    }
    // Só o histórico do projeto: nada de settings/commands/plugins aqui.
    let opt = migrate::Options::default();
    let plan = migrate::plan(src, dst, project, &opt)?;
    let (files, bytes) = plan.totals();
    let view = CopyPlanView {
        from: from.into(),
        to: to.into(),
        project: project.into(),
        sessions: plan.sessions.clone(),
        actions: plan.actions.iter().map(|a| a.describe()).collect(),
        files,
        bytes,
        already_there: !migrate::matching_project_dirs(dst, project).is_empty(),
    };
    Ok((plan, view))
}

/// Prévia da cópia (não escreve nada). A UI mostra isso e pede confirmação.
#[tauri::command(rename_all = "snake_case")]
pub async fn plan_project_copy<R: Runtime>(app: AppHandle<R>, project: String, from: String, to: String) -> CmdResult<CopyPlanView> {
    blocking(move || {
        let cfg = state::config(&app);
        Ok(copy_plan(&cfg, &from, &to, &project)?.1)
    })
    .await
}

/// Executa a cópia, emitindo `migrate-progress` (com `job`) enquanto copia. Devolve o log.
/// O plano é refeito aqui: nunca sobrescreve arquivo que já exista no destino.
#[tauri::command(rename_all = "snake_case")]
pub async fn apply_project_copy<R: Runtime>(app: AppHandle<R>, job: String, project: String, from: String, to: String) -> CmdResult<Vec<String>> {
    blocking(move || {
        let cfg = state::config(&app);
        let (plan, view) = copy_plan(&cfg, &from, &to, &project)?;
        let dst = cfg.account(&to).context("destino")?.clone();
        let mut sink = progress_sink(app.clone(), job.clone());
        let out = migrate::apply_with(&cfg, &dst, &plan, &migrate::Options::default(), &mut sink);
        emit_done(&app, &job, view.actions.len(), out.is_ok());
        let log = out?;
        let _ = app.emit(events::SESSIONS_CHANGED, SessionsChanged { accounts: vec![to, from], paths: vec![] });
        Ok(log)
    })
    .await
}

/// Último `migrate-progress` de uma operação (`done: true`), mesmo quando ela falha.
pub fn emit_done<R: Runtime>(app: &AppHandle<R>, job: &str, total_actions: usize, ok: bool) {
    let _ = app.emit(
        events::MIGRATE_PROGRESS,
        MigrateProgress {
            job: job.into(),
            action: total_actions,
            total_actions,
            label: if ok { "concluído".into() } else { "falhou".into() },
            files_done: 0,
            files_total: 0,
            bytes_done: 0,
            bytes_total: 0,
            done: true,
        },
    );
}

/// Fecho que converte o [`migrate::Progress`] em evento `migrate-progress`, no máximo a cada
/// [`PROGRESS_EVERY`] (copiar milhares de arquivos geraria eventos demais para a UI).
const PROGRESS_EVERY: Duration = Duration::from_millis(120);

pub fn progress_sink<R: Runtime>(app: AppHandle<R>, job: String) -> impl FnMut(migrate::Progress) {
    let mut last = Instant::now() - PROGRESS_EVERY;
    move |p: migrate::Progress| {
        let final_file = p.files_total > 0 && p.files_done == p.files_total;
        if last.elapsed() < PROGRESS_EVERY && !final_file {
            return;
        }
        last = Instant::now();
        let _ = app.emit(
            events::MIGRATE_PROGRESS,
            MigrateProgress {
                job: job.clone(),
                action: p.action,
                total_actions: p.total_actions,
                label: p.label.to_string(),
                files_done: p.files_done,
                files_total: p.files_total,
                bytes_done: p.bytes_done,
                bytes_total: p.bytes_total,
                done: false,
            },
        );
    }
}

pub fn setup<R: Runtime>(app: &mut tauri::App<R>) -> anyhow::Result<()> {
    crate::watcher::start(app.handle());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_subagent_transcripts() {
        assert!(is_subagent_file(Path::new(r"C:\c\projects\c--p\abc\subagents\agent-x.jsonl")));
        // A conversa principal e um `.jsonl` qualquer não contam.
        assert!(!is_subagent_file(Path::new(r"C:\c\projects\c--p\abc.jsonl")));
        assert!(!is_subagent_file(Path::new(r"C:\c\projects\c--p\abc\outro\agent-x.jsonl")));
    }

    #[test]
    fn picked_normalizes_and_routes() {
        let tmp = tempfile::tempdir().unwrap();
        let (acc_dir, proj) = (tmp.path().join("conta"), tmp.path().join("Projeto"));
        std::fs::create_dir_all(&proj).unwrap();
        let mut cfg = tandem_core::config::Config::default();
        cfg.accounts[0].config_dir = acc_dir.to_string_lossy().into();
        cfg.add_account("outra", None, Some(&tmp.path().join("outra").to_string_lossy()), None).unwrap();
        cfg.add_rule(&proj.to_string_lossy(), "outra").unwrap();

        // Barra final e `.` no caminho desaparecem, e o prefixo `\\?\` do canonicalize também.
        let p = picked(&cfg, &proj.join(".")).unwrap();
        assert!(!p.path.starts_with(r"\\?\") && !p.path.ends_with('\\'), "{}", p.path);
        assert_eq!(p.name, "Projeto");
        // A regra manda a pasta para a conta 'outra', e o motivo diz qual regra foi.
        assert_eq!(p.account, "outra");
        assert!(p.reason.starts_with("rule:"), "{}", p.reason);
        assert!(!p.known, "pasta sem histórico e fora da lista");

        // Depois de entrar na lista, passa a ser conhecida.
        cfg.add_folder(&p.path);
        assert!(picked(&cfg, &proj).unwrap().known);

        // Pasta que não existe é erro (o diálogo nativo não deveria devolver isso, mas o
        // comando também aceita um caminho digitado).
        assert!(picked(&cfg, &tmp.path().join("nao-existe")).is_err());
    }

    #[test]
    fn subagent_dir_sits_next_to_the_session() {
        // Caminho que `list_subagents` monta: `<sessionId>.jsonl` -> `<sessionId>/subagents`.
        let p = PathBuf::from(r"C:\c\projects\c--p\abc.jsonl");
        assert_eq!(p.with_extension("").join("subagents"), PathBuf::from(r"C:\c\projects\c--p\abc\subagents"));
    }
}

command_group!(
    list_projects,
    load_transcript,
    list_subagents,
    rename_session,
    pin_session,
    archive_session,
    pick_folder,
    open_folder,
    forget_folder,
    plan_project_copy,
    apply_project_copy,
    syntax_css,
    open_url,
    reveal_path,
);
