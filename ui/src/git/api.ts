/**
 * Comandos do painel "Controle de código" (`commands/git.rs`) e do executor de scripts
 * (`commands/runner.rs`). Toda operação que muda o repositório devolve o estado novo dele.
 */

import { invoke } from "../lib/tauri";
import type { Branch, Commit, CommitDetail, Package, RemoteOp, RepoStatus, RunInfo, RunView, Worktree } from "./types";

export const gitEvents = {
  /** Pedaço de saída de uma execução. Payload: `{ id, data }`. */
  RUN_OUTPUT: "run-output",
  /** Fim de uma execução. Payload: `RunInfo`. */
  RUN_EXIT: "run-exit",
} as const;

export const gitApi = {
  overview: (roots: string[]) => invoke<RepoStatus[]>("git_overview", { roots }),
  status: (repo: string) => invoke<RepoStatus>("git_status", { repo }),

  /** `paths` vazio = tudo. */
  stage: (repo: string, paths: string[]) => invoke<RepoStatus>("git_stage", { repo, paths }),
  unstage: (repo: string, paths: string[]) => invoke<RepoStatus>("git_unstage", { repo, paths }),
  /** `tracked` volta ao índice; `untracked` é apagado do disco. Sem volta. */
  discard: (repo: string, tracked: string[], untracked: string[]) => invoke<RepoStatus>("git_discard", { repo, tracked, untracked }),
  commit: (repo: string, message: string, o: { amend?: boolean; stageAll?: boolean; then?: "push" | "sync" | null } = {}) =>
    invoke<RepoStatus>("git_commit", { repo, message, amend: !!o.amend, stage_all: !!o.stageAll, then: o.then ?? null }),
  undoCommit: (repo: string) => invoke<RepoStatus>("git_undo_commit", { repo }),
  stash: (repo: string, message?: string | null) => invoke<RepoStatus>("git_stash", { repo, message: message ?? null }),
  stashPop: (repo: string) => invoke<RepoStatus>("git_stash_pop", { repo }),
  remote: (repo: string, op: RemoteOp) => invoke<RepoStatus>("git_remote", { repo, op }),

  branches: (repo: string) => invoke<Branch[]>("git_branches", { repo }),
  checkout: (repo: string, name: string, o: { remote?: boolean; detached?: boolean } = {}) =>
    invoke<RepoStatus>("git_checkout", { repo, name, remote: !!o.remote, detached: !!o.detached }),
  createBranch: (repo: string, name: string, from: string | null, doSwitch: boolean) =>
    invoke<RepoStatus>("git_create_branch", { repo, name, from, switch: doSwitch }),
  deleteBranch: (repo: string, name: string, force: boolean) => invoke<RepoStatus>("git_delete_branch", { repo, name, force }),
  renameBranch: (repo: string, old: string, next: string) => invoke<RepoStatus>("git_rename_branch", { repo, old, new: next }),
  merge: (repo: string, name: string) => invoke<RepoStatus>("git_merge", { repo, name }),

  worktrees: (repo: string) => invoke<Worktree[]>("git_worktrees", { repo }),
  worktreeAdd: (repo: string, path: string, branch: string, new_branch: boolean, from: string | null) =>
    invoke<Worktree[]>("git_worktree_add", { repo, path, branch, new_branch, from }),
  worktreeRemove: (repo: string, path: string, force: boolean) => invoke<Worktree[]>("git_worktree_remove", { repo, path, force }),

  log: (repo: string, all: boolean, limit: number) => invoke<Commit[]>("git_log", { repo, all, limit }),
  /** Diff de um arquivo em HTML. */
  diff: (repo: string, path: string, o: { staged?: boolean; untracked?: boolean } = {}) =>
    invoke<string>("git_diff", { repo, path, staged: !!o.staged, untracked: !!o.untracked }),
  show: (repo: string, hash: string) => invoke<CommitDetail>("git_show", { repo, hash }),
  /** Mensagem de commit escrita pelo Claude da conta dona da pasta. */
  commitMessage: (repo: string) => invoke<string>("git_commit_message", { repo }),

  // ---- executor de scripts ----
  packages: (root: string) => invoke<Package[]>("pkg_scripts", { root }),
  runStart: (cwd: string, script: string, manager: string) => invoke<RunInfo>("run_start", { cwd, script, manager }),
  runStop: (id: number) => invoke<void>("run_stop", { id }),
  runRemove: (id: number) => invoke<void>("run_remove", { id }),
  runList: () => invoke<RunView[]>("run_list"),
};
