/**
 * Tipos do painel "Controle de código" — espelho de `src-tauri/src/git.rs` e
 * `src-tauri/src/commands/runner.rs`. Campos em `snake_case`, como o Rust serializa.
 */

/** Um arquivo alterado. `x`: estado no índice (preparado); `y`: na pasta de trabalho. */
export interface Change {
  path: string;
  /** Nome antigo, num arquivo renomeado. */
  orig: string | null;
  /** `M` modificado · `A` novo · `D` apagado · `R` renomeado · `.` sem mudança · `?` não rastreado. */
  x: string;
  y: string;
  untracked: boolean;
  conflict: boolean;
}

export interface RepoStatus {
  path: string;
  name: string;
  /** Worktree adicional: caminho do repositório principal. */
  worktree_of: string | null;
  branch: string | null;
  /** Commit atual abreviado; `null` antes do primeiro commit. */
  head: string | null;
  detached: boolean;
  upstream: string | null;
  ahead: number;
  behind: number;
  has_remote: boolean;
  /** Operação pela metade: `merge` | `rebase` | `cherry-pick` | `revert`. */
  state: string | null;
  changes: Change[];
  truncated: boolean;
  /** O `git status` falhou: a mensagem do git. */
  error: string | null;
}

export interface Branch {
  name: string;
  remote: boolean;
  current: boolean;
  sha: string;
  upstream: string | null;
  /** `ahead 1, behind 2`, `gone` ou vazio. */
  track: string;
  date: string | null;
  subject: string;
  /** Pasta da worktree em que a branch está em uso. */
  worktree: string | null;
}

export interface Worktree {
  path: string;
  head: string | null;
  branch: string | null;
  main: boolean;
  bare: boolean;
  detached: boolean;
  locked: boolean;
  prunable: boolean;
}

export interface Commit {
  hash: string;
  parents: string[];
  author: string;
  date: string;
  /** `HEAD -> main`, `origin/main`, `tag: v1`. */
  refs: string[];
  subject: string;
}

export interface CommitDetail {
  message: string;
  /** Diff em HTML pronto (mesmas classes do diff do chat). */
  html: string;
}

export interface Script {
  name: string;
  command: string;
}

export interface Package {
  /** Pasta do `package.json` — é o `cwd` da execução. */
  dir: string;
  /** Caminho relativo ao repositório (`""` = a raiz). */
  rel: string;
  name: string;
  /** `npm` | `pnpm` | `yarn` | `bun`. */
  manager: string;
  scripts: Script[];
}

export interface RunInfo {
  id: number;
  cwd: string;
  package: string;
  script: string;
  /** `pnpm run start:dev`. */
  command: string;
  started: number;
  running: boolean;
  code: number | null;
  /** Parado pelo usuário. */
  stopped: boolean;
}

export interface RunView extends RunInfo {
  output: string;
}

/** Operações de rede de `git_remote`. */
export type RemoteOp = "fetch" | "pull" | "push" | "sync" | "publish";

/** Arquivos preparados (entram no próximo commit). */
export function staged(r: RepoStatus): Change[] {
  return r.changes.filter((c) => !c.untracked && !c.conflict && c.x !== ".");
}

/** Arquivos com mudança na pasta de trabalho, ainda não preparada. */
export function unstaged(r: RepoStatus): Change[] {
  return r.changes.filter((c) => !c.conflict && (c.untracked || c.y !== "."));
}

export function conflicts(r: RepoStatus): Change[] {
  return r.changes.filter((c) => c.conflict);
}

/** Compara caminhos do Windows sem diferenciar maiúsculas nem o tipo de barra. */
export function samePath(a: string, b: string): boolean {
  const n = (s: string) => s.replace(/\//g, "\\").replace(/\\+$/, "").toLowerCase();
  return n(a) === n(b);
}

/** `a` está dentro de `b` (ou é a própria `b`)? */
export function insidePath(a: string, b: string): boolean {
  const n = (s: string) => s.replace(/\//g, "\\").replace(/\\+$/, "").toLowerCase();
  const [x, y] = [n(a), n(b)];
  return x === y || x.startsWith(y + "\\");
}
