/**
 * Tipos do JSON que os comandos Tauri devolvem (`src-tauri/src/commands/*.rs`).
 *
 * São ESCRITOS À MÃO, e isso é uma decisão, não preguiça: gerar com `ts-rs` exigiria anotar os
 * structs em `commands/accounts.rs`, `commands/chat.rs` e `commands/metrics.rs`, que pertencem a
 * outros agentes neste momento, e exigiria um `#[derive(TS)]` em tipos do `tandem-core` também.
 * O arquivo equivalente da interface antiga (`ui-leptos/src/types.rs`) já era um espelho manual,
 * então isto não é um retrocesso. Se um dia valer gerar, o caminho é:
 *   1. `ts-rs` em `src-tauri/Cargo.toml` (dev-dependency);
 *   2. `#[derive(TS)] #[ts(export, export_to = "../ui/src/lib/generated/")]` nos structs de saída;
 *   3. um `#[test] fn exporta_tipos()` — `cargo test` passa a gerar os `.d.ts`.
 *
 * Convenções do backend que valem para tudo aqui:
 * - os comandos usam `rename_all = "snake_case"`, então **os campos chegam em snake_case** e os
 *   argumentos do `invoke` também vão em snake_case;
 * - todo struct de saída tem `#[serde(default)]`, então campo novo no Rust não quebra a
 *   interface antiga e campo ausente chega como o default do tipo;
 * - erro de comando chega como **string** (a promessa do `invoke` rejeita com a mensagem).
 */

/* =============================================================================================
   Contas (`list_accounts`, `get_config`, `add_account`, ...)
   ============================================================================================= */

export interface Identity {
  email: string | null;
  organization: string | null;
  account_uuid: string | null;
  organization_uuid: string | null;
}

/** Janela de limite do plano: 5h, semanal, semanal por modelo. */
export interface LimitWindow {
  /** `five_hour` | `seven_day` | `seven_day_opus` | `seven_day_sonnet` | ... */
  kind: string;
  label: string;
  percent: number;
  /** ISO 8601. */
  resets_at: string | null;
  /** `normal` | `warning` | `critical` | ... */
  severity: string | null;
  hours: number;
}

export interface ExtraUsage {
  enabled: boolean;
  used: number;
  limit: number;
  percent: number;
  currency: string;
  disabled_reason: string | null;
}

/**
 * Limites como o **cache do CLI** os reporta. É o que a tela de Contas e a barra de status usam.
 * O painel de consumo tem uma versão mais rica (`commands/metrics.rs` → `AccountLimits`), com
 * projeção e dado ao vivo; esse tipo pertence ao agente do painel.
 */
export interface Limits {
  account: string;
  /** Quando o CLI gravou o cache (ms desde 1970). */
  fetched_ms: number;
  /** O cache é de outra identidade: o dado não vale para esta conta. */
  other_identity: boolean;
  windows: LimitWindow[];
  extra: ExtraUsage | null;
  /** (superfície, %) da semana: Claude Code, Chats, Cowork... */
  breakdown: [string, number][];
}

export interface AccountView {
  id: string;
  name: string;
  /** Cor da conta. Entra no CSS como `--acc` (ver `styles.css`). */
  color: string;
  config_dir: string;
  dir: string;
  is_default: boolean;
  default_model: string | null;
  dir_exists: boolean;
  has_credentials: boolean;
  identity: Identity | null;
  rules: string[];
  limits: Limits | null;
  login_in_progress: boolean;
}

export interface Rule {
  prefix: string;
  account: string;
}

export interface ConfigView {
  config_path: string;
  default_account: string;
  claude_path: string | null;
  claude_exe: string | null;
  claude_exe_error: string | null;
  rules: Rule[];
  /** projeto (caminho) -> id da conta. */
  overrides: Record<string, string>;
}

export interface AddAccountResult {
  account: AccountView;
  log: string[];
}

/** "email · org" ou "não logado". */
export function identityLabel(a: Pick<AccountView, "identity">): string {
  const i = a.identity;
  if (i?.email && i.organization) return `${i.email} · ${i.organization}`;
  if (i?.email) return i.email;
  return "não logado";
}

/** A conta tem login? (Credencial no disco ou identidade no `.claude.json`.) */
export function hasLogin(a: Pick<AccountView, "has_credentials" | "identity">): boolean {
  return a.has_credentials || !!a.identity?.email;
}

/** Janela de limite pelo tipo. */
export function limitWindow(l: Limits | null | undefined, kind: string): LimitWindow | undefined {
  return l?.windows.find((w) => w.kind === kind);
}

/* =============================================================================================
   Conversas (`list_projects`)
   ============================================================================================= */

export interface SessionItem {
  id: string;
  account: string;
  /** Caminho do `.jsonl` — é o argumento de `load_transcript`. */
  path: string;
  title: string;
  custom_title: string | null;
  first_prompt: string | null;
  /** ISO 8601. */
  started: string | null;
  updated: string | null;
  prompts: number;
  assistant_messages: number;
  size: number;
  pinned: boolean;
  archived: boolean;
}

export interface ProjectNode {
  path: string;
  name: string;
  updated: string | null;
  /** Outras contas que também têm histórico nesta pasta. */
  also_in: string[];
  override_account: string | null;
  /** A pasta foi aberta à mão ("Abrir pasta") e está salva na config. */
  manual: boolean;
  sessions: SessionItem[];
}

/**
 * Pasta temporária ou de rascunho? São as que poluíam a barra lateral: o `scratch-2026-11-09-8628`
 * que scripts e agentes criam, o `tmpab12cd34` do Python, e tudo dentro da pasta TEMP do Windows.
 * A barra lateral recolhe estas num grupo "Temporários" (sem esconder: a busca acha).
 */
export function isTempProject(p: Pick<ProjectNode, "path" | "name">): boolean {
  const caminho = p.path.replace(/\//g, "\\").toLowerCase();
  if (/\\appdata\\local\\temp(\\|$)/.test(caminho) || /\\(tmp|temp)\\/.test(caminho)) return true;
  return /^scratch[-_]/i.test(p.name) || /^tmp[a-z0-9_-]{5,}$/i.test(p.name);
}

export interface AccountTree {
  account: string;
  name: string;
  color: string;
  is_default: boolean;
  projects: ProjectNode[];
}

/* =============================================================================================
   Abrir pasta (`pick_folder`, `open_folder`)
   ============================================================================================= */

export interface PickedFolder {
  path: string;
  name: string;
  /** Conta sugerida pelas regras/override (dá para trocar). */
  account: string;
  /** Por que essa conta: `override` | `rule:<prefixo>` | `default`. */
  reason: string;
  /** Já está na lista, ou alguma conta tem conversa nela (ou abaixo dela). */
  known: boolean;
}

/** Explica em português de onde veio a conta sugerida. */
export function reasonText(reason: string): string {
  if (reason.startsWith("rule:")) return `regra da pasta ${reason.slice(5)}`;
  if (reason === "override") return "override manual desta pasta";
  return "conta padrão (nenhuma regra casou)";
}

/* =============================================================================================
   Copiar histórico entre contas (`plan_project_copy`, `apply_project_copy`)
   ============================================================================================= */

export interface CopyPlanView {
  from: string;
  to: string;
  project: string;
  /** `sessionId`s que seriam copiados. */
  sessions: string[];
  /** Uma linha por ação (`Action::describe()` no Rust). */
  actions: string[];
  files: number;
  bytes: number;
  /** Já existe conversa dessa pasta na conta de destino. */
  already_there: boolean;
}

/** Payload do evento `migrate-progress`. */
export interface MigrateProgress {
  /** Identifica a operação (o mesmo valor que foi enviado no comando). */
  job: string;
  action: number;
  total_actions: number;
  label: string;
  files_done: number;
  files_total: number;
  bytes_done: number;
  bytes_total: number;
  done: boolean;
}

/** 0–100, por bytes quando há, senão por ações. */
export function migratePercent(p: MigrateProgress): number {
  if (p.done) return 100;
  if (p.bytes_total > 0) return Math.min(100, Math.max(0, (p.bytes_done / p.bytes_total) * 100));
  if (p.total_actions > 0) return Math.min(100, Math.max(0, (p.action / p.total_actions) * 100));
  return 0;
}

/* =============================================================================================
   Sub-agentes (`list_subagents`)
   ============================================================================================= */

export interface SubagentInfo {
  agent_id: string;
  /** `tool_use_id` da chamada `Task` que criou o sub-agente (liga o cartão à transcrição). */
  tool_use_id: string;
  agent_type: string;
  description: string;
  /** Caminho do `.jsonl`. */
  path: string;
  finished: boolean;
  messages: number;
  size: number;
}

/** "Explore · achar o parser" (ou só o que houver). */
export function subagentLabel(s: SubagentInfo): string {
  if (s.agent_type && s.description) return `${s.agent_type} · ${s.description}`;
  return s.agent_type || s.description || s.agent_id;
}

/* =============================================================================================
   Transcrição (`load_transcript`) — base para o agente do chat
   ---------------------------------------------------------------------------------------------
   `html` e `input_html` já vêm **sanitizados** do backend (`src-tauri/src/render.rs`): podem ir
   em `dangerouslySetInnerHTML`. Não monte HTML a partir de texto do modelo no front.
   ============================================================================================= */

export interface ToolResult {
  html: string;
  is_error: boolean;
  truncated: boolean;
  /**
   * Quantas imagens o resultado trouxe (um `Read` de `.png` devolve a imagem dentro do
   * `tool_result`). Só a contagem: os pixels vêm por `chat_message_images`, sob demanda.
   */
  images: number;
}

export type Item =
  | { kind: "user"; uuid: string; ts: string | null; html: string; images: number }
  | { kind: "assistant"; uuid: string; ts: string | null; model: string | null; html: string }
  | { kind: "thinking"; uuid: string; ts: string | null; html: string }
  | { kind: "tool"; id: string; ts: string | null; name: string; summary: string; input_html: string; result: ToolResult | null }
  /** `level`: command | info | notice | warning | error | compact. */
  | { kind: "system"; ts: string | null; level: string; html: string };

export interface Transcript {
  session_id: string | null;
  cwd: string | null;
  items: Item[];
}

/* =============================================================================================
   Eventos do backend
   ============================================================================================= */

/** Payload de `sessions-changed`. */
export interface SessionsChanged {
  accounts: string[];
  /** `.jsonl` alterados. Vazio = não informado (considere tudo da conta como alterado). */
  paths: string[];
}

/** O evento afeta este `.jsonl` desta conta? (Caminho do Windows: `/` = `\`, sem caixa.) */
export function touches(e: SessionsChanged, account: string, path: string): boolean {
  const norm = (p: string) => p.replace(/\//g, "\\").toLowerCase();
  if (!e.accounts.includes(account)) return false;
  return e.paths.length === 0 || e.paths.some((p) => norm(p) === norm(path));
}

/** Payload de `account-login-finished`. */
export interface LoginFinished {
  id: string;
  ok: boolean;
  error: string | null;
}

/* =============================================================================================
   Preferências visuais (`get_ui_prefs`, `set_ui_prefs`, `refresh_window_glass`)
   ============================================================================================= */

export const THEME_IDS = ["aurora", "tahoe", "sunset", "ocean", "forest", "mono", "constellation", "liquid", "boreal", "ferrugem", "terminal", "bento", "brutal", "synthwave", "papel", "abissal", "holo", "argila", "noir", "musgo", "blueprint", "deco", "gelo", "pixel", "memphis", "relevo", "cosmos", "mesh", "sakura", "turbo", "suico", "lousa"] as const;
export type ThemeId = (typeof THEME_IDS)[number];

export const FX_LEVELS = ["full", "subtle", "off"] as const;
export type FxLevel = (typeof FX_LEVELS)[number];

/** `mica` e `acrylic` = vidro de verdade; `none` = fundo sólido do tema. */
export type BackdropKind = "mica" | "acrylic" | "none";

export interface UiPrefsView {
  theme: string;
  effects: string;
  backdrop: BackdropKind;
  /** O Windows está no modo escuro? Só o tema `tahoe` usa isso. */
  system_dark: boolean;
  maximized: boolean;
}

/* =============================================================================================
   Navegação (abas) — só do front, não vem do backend
   ============================================================================================= */

export interface SessionRef {
  id: string;
  /** Caminho do `.jsonl`. */
  path: string;
  title: string;
}

/** Destino de uma aba de chat: conta + pasta do projeto + conversa (ou nova, se `null`). */
export interface ChatTarget {
  account: string;
  project: string;
  session: SessionRef | null;
}

export interface SubagentRef {
  path: string;
  label: string;
}

export type TabKind =
  | { kind: "chat"; target: ChatTarget }
  | { kind: "usage" }
  | { kind: "accounts" }
  | { kind: "subagent"; ref: SubagentRef }
  /**
   * Mapa de agentes de uma conversa (dono: o agente do chat, `ui/src/agents/AgentsPage.tsx`).
   * Única por conversa. `chatTab` é a aba de chat de onde foi aberto (para ler o estado ao
   * vivo dos sub-agentes); fica FORA da comparação de `sameTab`.
   */
  | { kind: "agents"; target: ChatTarget; chatTab?: number }
  /**
   * Editor de um arquivo `.env` (`ui/src/git/Env.tsx`). A aba guarda só ONDE o arquivo está;
   * o conteúdo é segredo e nunca entra aqui (isto vai para o `localStorage` ao lembrar as abas).
   */
  | { kind: "env"; repo: string; path: string }
  /**
   * Visualizador de um arquivo gerado na conversa (`ui/src/viewer/FilePage.tsx`): markdown,
   * HTML, imagem, docx, planilha, SQLite, CSV, texto. Só o caminho; o conteúdo é relido.
   */
  | { kind: "file"; path: string; name: string };

export interface Tab {
  id: number;
  kind: TabKind;
}

/** Compara caminhos do jeito do Windows (`/` = `\`, sem diferenciar maiúsculas). */
function sameFile(a: string, b: string): boolean {
  return !!a && a.replace(/\//g, "\\").toLowerCase() === b.replace(/\//g, "\\").toLowerCase();
}

/**
 * Duas abas mostram a **mesma conversa**?
 *
 * Compara só conta + `session_id` (ou o caminho do `.jsonl`). O título fica de fora DE PROPÓSITO:
 * ele muda quando o CLI gera o dele, e incluí-lo fazia a mesma conversa abrir numa segunda aba.
 * "Nova conversa" (`session: null`) nunca casa com nada, então sempre abre uma aba nova.
 */
export function sameSession(a: ChatTarget, b: ChatTarget): boolean {
  if (!a.session || !b.session) return false;
  if (a.account !== b.account) return false;
  return (!!a.session.id && a.session.id === b.session.id) || sameFile(a.session.path, b.session.path);
}

/** Duas abas são a mesma aba? */
export function sameTab(a: TabKind, b: TabKind): boolean {
  if (a.kind !== b.kind) return false;
  if (a.kind === "chat" && b.kind === "chat") return sameSession(a.target, b.target);
  if (a.kind === "subagent" && b.kind === "subagent") return sameFile(a.ref.path, b.ref.path);
  if (a.kind === "agents" && b.kind === "agents") return sameSession(a.target, b.target);
  if (a.kind === "env" && b.kind === "env") return sameFile(a.repo, b.repo) && a.path === b.path;
  if (a.kind === "file" && b.kind === "file") return sameFile(a.path, b.path);
  return true; // `usage` e `accounts` são únicas.
}
