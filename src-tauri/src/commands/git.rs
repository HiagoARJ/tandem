//! Comandos do painel "Controle de código": a lógica está em `crate::git`; aqui só se liga cada
//! operação ao `invoke` do JS, fora da thread principal.
//!
//! Convenção: toda operação que muda o repositório devolve o [`RepoStatus`] novo, para a
//! interface redesenhar a linha sem uma segunda chamada.
//!
//! A mensagem de commit escrita pela IA ([`git_commit_message`]) usa o `claude.exe` da conta
//! dona da pasta (a mesma regra das conversas: override > regra de prefixo > conta padrão), em
//! modo de uma resposta só, sem ferramentas e sem gravar conversa.

use crate::commands::chat::diff;
use crate::error::CmdResult;
use crate::git::{self, Branch, Commit, RepoStatus, Worktree};
use crate::render::escape;
use crate::state::{self, blocking};
use anyhow::{bail, Context, Result};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tandem_core::accounts;
use tandem_core::config::Config;
use tauri::{AppHandle, Runtime};

/// Acima disso o diff não é desenhado (um `package-lock.json` regenerado tem dezenas de MB).
const MAX_PATCH: usize = 1_500_000;
/// Quanto do diff vai para a IA. O que passa disso é cortado, com aviso no próprio texto.
const MAX_AI_DIFF: usize = 48_000;
/// Prazo da resposta da IA.
const AI_TIMEOUT: Duration = Duration::from_secs(120);

/// Roda `f` no repositório e devolve o estado novo dele.
async fn act(repo: String, f: impl FnOnce(&Path) -> Result<()> + Send + 'static) -> CmdResult<RepoStatus> {
    blocking(move || {
        f(Path::new(&repo))?;
        Ok(git::status_of(&repo))
    })
    .await
}

/// Repositórios das pastas `roots` (e as worktrees deles), cada um com o estado atual.
#[tauri::command(rename_all = "snake_case")]
pub async fn git_overview(roots: Vec<String>) -> CmdResult<Vec<RepoStatus>> {
    blocking(move || Ok(git::overview(&roots))).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn git_status(repo: String) -> CmdResult<RepoStatus> {
    blocking(move || Ok(git::status_of(&repo))).await
}

/// Prepara os caminhos (`paths` vazio = tudo).
#[tauri::command(rename_all = "snake_case")]
pub async fn git_stage(repo: String, paths: Vec<String>) -> CmdResult<RepoStatus> {
    act(repo, move |r| git::stage(r, &paths)).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn git_unstage(repo: String, paths: Vec<String>) -> CmdResult<RepoStatus> {
    act(repo, move |r| git::unstage(r, &paths)).await
}

/// Descarta mudanças: `tracked` volta ao índice, `untracked` é apagado do disco.
#[tauri::command(rename_all = "snake_case")]
pub async fn git_discard(repo: String, tracked: Vec<String>, untracked: Vec<String>) -> CmdResult<RepoStatus> {
    act(repo, move |r| git::discard(r, &tracked, &untracked)).await
}

/// Commit e, opcionalmente, o que vem depois: `then` = `push` | `sync`.
#[tauri::command(rename_all = "snake_case")]
pub async fn git_commit(repo: String, message: String, amend: bool, stage_all: bool, then: Option<String>) -> CmdResult<RepoStatus> {
    act(repo, move |r| {
        git::commit(r, &message, amend, stage_all)?;
        match then.as_deref() {
            Some("push") => git::push(r).context("o commit foi feito, mas o envio falhou"),
            Some("sync") => git::sync(r).context("o commit foi feito, mas a sincronização falhou"),
            _ => Ok(()),
        }
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn git_undo_commit(repo: String) -> CmdResult<RepoStatus> {
    act(repo, git::undo_commit).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn git_stash(repo: String, message: Option<String>) -> CmdResult<RepoStatus> {
    act(repo, move |r| git::stash(r, message.as_deref())).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn git_stash_pop(repo: String) -> CmdResult<RepoStatus> {
    act(repo, git::stash_pop).await
}

/// Operação de rede na branch atual: `fetch` | `pull` | `push` | `sync` | `publish`.
#[tauri::command(rename_all = "snake_case")]
pub async fn git_remote(repo: String, op: String) -> CmdResult<RepoStatus> {
    act(repo, move |r| match op.as_str() {
        "fetch" => git::fetch(r),
        "pull" => git::pull(r),
        "push" => git::push(r),
        "sync" => git::sync(r),
        "publish" => git::publish(r),
        outro => bail!("operação desconhecida: {outro}"),
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn git_branches(repo: String) -> CmdResult<Vec<Branch>> {
    blocking(move || git::branches(Path::new(&repo))).await
}

/// Troca de branch. `remote`: `name` é uma branch remota (`origin/x`). `detached`: `name` é um commit.
#[tauri::command(rename_all = "snake_case")]
pub async fn git_checkout(repo: String, name: String, remote: bool, detached: bool) -> CmdResult<RepoStatus> {
    act(repo, move |r| if detached { git::checkout_detached(r, &name) } else { git::checkout(r, &name, remote) }).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn git_create_branch(repo: String, name: String, from: Option<String>, switch: bool) -> CmdResult<RepoStatus> {
    act(repo, move |r| git::create_branch(r, &name, from.as_deref(), switch)).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn git_delete_branch(repo: String, name: String, force: bool) -> CmdResult<RepoStatus> {
    act(repo, move |r| git::delete_branch(r, &name, force)).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn git_rename_branch(repo: String, old: String, new: String) -> CmdResult<RepoStatus> {
    act(repo, move |r| git::rename_branch(r, &old, &new)).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn git_merge(repo: String, name: String) -> CmdResult<RepoStatus> {
    act(repo, move |r| git::merge(r, &name)).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn git_worktrees(repo: String) -> CmdResult<Vec<Worktree>> {
    blocking(move || git::worktrees(Path::new(&repo))).await
}

/// Cria uma worktree e devolve a lista atualizada.
#[tauri::command(rename_all = "snake_case")]
pub async fn git_worktree_add(repo: String, path: String, branch: String, new_branch: bool, from: Option<String>) -> CmdResult<Vec<Worktree>> {
    blocking(move || {
        let r = Path::new(&repo);
        git::worktree_add(r, &path, &branch, new_branch, from.as_deref())?;
        git::worktrees(r)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn git_worktree_remove(repo: String, path: String, force: bool) -> CmdResult<Vec<Worktree>> {
    blocking(move || {
        let r = Path::new(&repo);
        git::worktree_remove(r, &path, force)?;
        git::worktrees(r)
    })
    .await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn git_log(repo: String, all: bool, limit: u32) -> CmdResult<Vec<Commit>> {
    blocking(move || git::log(Path::new(&repo), all, limit)).await
}

fn too_big() -> String {
    "<div class=\"diff\"><div class=\"diff-empty\">diff grande demais para mostrar aqui</div></div>".to_string()
}

fn patch_to_html(patch: &str) -> String {
    if patch.len() > MAX_PATCH {
        return too_big();
    }
    // Conflito sem resolver sai como "combined diff" (duas colunas de sinal): vai como texto.
    if patch.contains("\ndiff --cc ") || patch.starts_with("diff --cc ") {
        return format!("<pre class=\"plain\">{}</pre>", escape(patch));
    }
    diff::patch_html(patch)
}

/// Diff de um arquivo em HTML (mesmo desenho dos cards de edição do chat).
#[tauri::command(rename_all = "snake_case")]
pub async fn git_diff(repo: String, path: String, staged: bool, untracked: bool) -> CmdResult<String> {
    blocking(move || {
        let r = Path::new(&repo);
        if untracked {
            let file = r.join(&path);
            let md = std::fs::metadata(&file).with_context(|| format!("lendo {path}"))?;
            if md.len() as usize > MAX_PATCH {
                return Ok(too_big());
            }
            let bytes = std::fs::read(&file)?;
            if bytes.contains(&0) {
                return Ok(diff::patch_html(&format!("diff --git a/{path} b/{path}\nnew file mode 100644\nBinary files differ\n")));
            }
            return Ok(diff::added_html(&path, &String::from_utf8_lossy(&bytes)));
        }
        let html = patch_to_html(&git::diff_file(r, &path, staged)?);
        Ok(if html.is_empty() { diff::patch_html(&format!("diff --git a/{path} b/{path}\n")) } else { html })
    })
    .await
}

#[derive(Debug, Clone, Serialize)]
pub struct CommitDetail {
    pub message: String,
    pub html: String,
}

/// Mensagem completa e diff de um commit.
#[tauri::command(rename_all = "snake_case")]
pub async fn git_show(repo: String, hash: String) -> CmdResult<CommitDetail> {
    blocking(move || {
        let r = Path::new(&repo);
        Ok(CommitDetail { message: git::show_message(r, &hash)?, html: patch_to_html(&git::show_patch(r, &hash)?) })
    })
    .await
}

// ---------------------------------------------------------------------------------------------
// Mensagem de commit pela IA
// ---------------------------------------------------------------------------------------------

const AI_SYSTEM: &str = "Você escreve mensagens de commit do git. Responda somente com a mensagem de commit, em texto puro: \
sem explicação, sem saudação, sem cercas de código e sem aspas em volta.";

/// Corta `s` em no máximo `max` bytes, sem partir um caractere no meio.
fn truncate(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// Pedido que vai para a IA (pelo stdin).
fn ai_prompt(ctx: &git::CommitContext, language: &str) -> String {
    let mut p = String::from(
        "Escreva a mensagem de commit para as mudanças abaixo.\n\n\
         Regras:\n\
         - Primeira linha: resumo no imperativo, com até 72 caracteres.\n\
         - Só se a mudança pedir, uma linha em branco e um corpo curto dizendo o porquê.\n\
         - Siga o idioma e a convenção dos commits recentes do repositório (prefixos como `feat:`/`fix:`, escopo, maiúsculas).\n",
    );
    if ctx.recent.is_empty() {
        let lang = if language.trim().is_empty() { "português do Brasil" } else { language.trim() };
        p.push_str(&format!("- O repositório ainda não tem commits: escreva em {lang}.\n"));
    } else {
        p.push_str("\nCommits recentes:\n");
        for s in &ctx.recent {
            p.push_str(&format!("- {s}\n"));
        }
    }
    if !ctx.untracked.is_empty() {
        p.push_str("\nArquivos novos (ainda sem diff):\n");
        for f in ctx.untracked.iter().take(80) {
            p.push_str(&format!("- {f}\n"));
        }
    }
    if !ctx.diff.trim().is_empty() {
        let cut = truncate(&ctx.diff, MAX_AI_DIFF);
        p.push_str("\nMudanças:\n");
        p.push_str(cut);
        if cut.len() < ctx.diff.len() {
            p.push_str("\n[... diff cortado por tamanho; o resumo de arquivos no começo está completo ...]\n");
        }
    }
    p
}

/// Tira o que a IA às vezes põe em volta da mensagem: cerca de código e aspas.
fn clean_message(raw: &str) -> String {
    let mut t = raw.trim();
    if let Some(inner) = t.strip_prefix("```") {
        let inner = inner.split_once('\n').map(|(_, rest)| rest).unwrap_or(inner);
        t = inner.trim_end().strip_suffix("```").unwrap_or(inner).trim();
    }
    let one_line = !t.contains('\n');
    for q in ['"', '\'', '`'] {
        if one_line && t.len() >= 2 && t.starts_with(q) && t.ends_with(q) {
            t = &t[1..t.len() - 1];
        }
    }
    t.trim().to_string()
}

fn generate_message(cfg: &Config, repo: &Path) -> Result<String> {
    let ctx = git::commit_context(repo)?;
    if ctx.diff.trim().is_empty() && ctx.untracked.is_empty() {
        bail!("não há mudanças para descrever");
    }
    let acc = cfg.account_for(&repo.to_string_lossy());
    let mut cmd = accounts::claude_command(cfg, acc)?;
    // Uma resposta só: sem ferramentas, sem MCP, sem comandos e sem gravar conversa (não aparece
    // na lista de conversas da conta). `--tools ""` fica por último porque aceita vários valores.
    cmd.args(["-p", "--model", "haiku", "--output-format", "text", "--no-session-persistence", "--strict-mcp-config"])
        .args(["--disable-slash-commands", "--system-prompt", AI_SYSTEM, "--tools", ""])
        .current_dir(repo)
        .env_remove("CLAUDECODE")
        .env("CLAUDE_CODE_ENTRYPOINT", "sdk-rust");
    let out = git::exec(cmd, Some(&ai_prompt(&ctx, &cfg.language)), AI_TIMEOUT, "claude -p").context("não consegui executar o Claude Code")?;
    if !out.ok {
        bail!("o Claude da conta '{}' não respondeu: {}", acc.name, truncate(&out.message(), 600));
    }
    let msg = clean_message(&out.stdout);
    if msg.is_empty() {
        bail!("o Claude da conta '{}' devolveu uma resposta vazia", acc.name);
    }
    Ok(msg)
}

/// Mensagem de commit escrita pela IA para o que está preparado (ou, sem nada preparado, para
/// todas as mudanças). Gasta uma chamada pequena do plano da conta dona da pasta.
#[tauri::command(rename_all = "snake_case")]
pub async fn git_commit_message<R: Runtime>(app: AppHandle<R>, repo: String) -> CmdResult<String> {
    blocking(move || generate_message(&state::config(&app), &PathBuf::from(repo))).await
}

pub fn setup<R: Runtime>(_app: &mut tauri::App<R>) -> anyhow::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn message_cleanup() {
        assert_eq!(clean_message("```\nfeat: x\n\ncorpo\n```\n"), "feat: x\n\ncorpo");
        assert_eq!(clean_message("```text\nfix: y\n```"), "fix: y");
        assert_eq!(clean_message("  \"Corrige o \"total\" do pedido\"  "), "Corrige o \"total\" do pedido");
        // Aspas só saem quando envolvem a mensagem de uma linha inteira.
        assert_eq!(clean_message("fix: trata \"x\"\n\n'y'"), "fix: trata \"x\"\n\n'y'");
    }

    #[test]
    fn prompt_carries_context_and_cuts_the_diff() {
        let ctx = git::CommitContext { diff: "ç".repeat(MAX_AI_DIFF), untracked: vec!["novo.ts".into()], recent: vec!["feat(api): rota".into()] };
        let p = ai_prompt(&ctx, "");
        assert!(p.contains("- feat(api): rota") && p.contains("- novo.ts") && p.contains("diff cortado"));
        let sem = ai_prompt(&git::CommitContext { diff: "x".into(), untracked: vec![], recent: vec![] }, "");
        assert!(sem.contains("português do Brasil") && !sem.contains("Commits recentes"));
    }
}

command_group!(
    git_overview,
    git_status,
    git_stage,
    git_unstage,
    git_discard,
    git_commit,
    git_undo_commit,
    git_stash,
    git_stash_pop,
    git_remote,
    git_branches,
    git_checkout,
    git_create_branch,
    git_delete_branch,
    git_rename_branch,
    git_merge,
    git_worktrees,
    git_worktree_add,
    git_worktree_remove,
    git_log,
    git_diff,
    git_show,
    git_commit_message,
);
