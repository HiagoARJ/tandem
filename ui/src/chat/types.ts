/**
 * Tipos do chat ao vivo. Espelham o JSON de `src-tauri/src/commands/chat.rs` (o evento
 * `chat-event` e as respostas dos comandos `chat_*`). Porte de `ui-leptos/src/chat/types.rs`.
 *
 * Por que ficam AQUI e não em `src/lib/types.ts`: `lib/` é compartilhado com o agente do painel
 * de consumo, e a regra da leva é preferir arquivo novo a edição em compartilhado. `Item`,
 * `ToolResult` e `Transcript` continuam vindo de `lib/types.ts` — são de todo mundo.
 *
 * Convenções do backend que valem aqui:
 * - campos em **snake_case** (os comandos usam `rename_all = "snake_case"`);
 * - todo struct de saída tem `#[serde(default)]`, então campo ausente chega como o default;
 * - `html` e `input_html` já vêm **sanitizados** (`src-tauri/src/render.rs`): podem ir em
 *   `dangerouslySetInnerHTML`.
 */

import type { Item } from "../lib/types";

/* =============================================================================================
   Evento `chat-event`
   ---------------------------------------------------------------------------------------------
   O Rust serializa como `{"kind": "...", "data": {...}}` (`#[serde(tag = "kind", content =
   "data")]`), então a união aqui é discriminada por `kind` com a carga em `data`.
   ============================================================================================= */

/** Pedido de permissão pronto para o diálogo (ferramenta, plano ou pergunta). */
export interface PermissionView {
  request_id: string;
  tool_name: string;
  display_name: string;
  title: string | null;
  description: string | null;
  decision_reason: string | null;
  blocked_path: string | null;
  /** `tool` | `plan` (ExitPlanMode) | `question` (AskUserQuestion). */
  kind: string;
  /** Resumo de uma linha (comando, caminho...). */
  summary: string;
  /** Entrada renderizada (comando realçado, diff da edição...). */
  input_html: string;
  plan_html: string | null;
  plan_file: string | null;
  /** Texto de cada sugestão de "permitir sempre". */
  suggestions: string[];
  can_always: boolean;
  default_to_no: boolean;
  /** Sub-agente que pediu (quando não é a conversa principal). */
  agent_id: string | null;
  /** Entrada crua. AskUserQuestion: `questions[]` com `options`, `multiSelect`, `preview`. */
  input: unknown;
}

/** Fim de turno, resumido. */
export interface ResultView {
  subtype: string;
  is_error: boolean;
  /** Turno interrompido pelo usuário (Esc). */
  interrupted: boolean;
  duration_ms: number;
  cost_usd: number;
  num_turns: number;
  input_tokens: number;
  output_tokens: number;
  cache_read_tokens: number;
  cache_write_tokens: number;
  context_window: number | null;
  errors: string[];
}

export type ChatEvent =
  /** `system/init` (a cada turno): sessão, modelo e modo vigentes. */
  | { kind: "init"; data: { session_id: string; model: string; permission_mode: string; cwd: string; version: string } }
  /** Conversa nova ganhou id e `.jsonl`: a aba passa a apontar para ela. */
  | { kind: "session"; data: { session_id: string; path: string | null; title: string | null } }
  /** `system/status`: `requesting`, `compacting` ou `null`, e troca de modo. */
  | { kind: "status"; data: { status: string | null; permission_mode: string | null } }
  /** Começo de um bloco da resposta (`text`, `thinking`, `tool_use`). */
  | { kind: "block_start"; data: { index: number; block: string; tool_id: string | null; tool_name: string | null } }
  | { kind: "text_delta"; data: { index: number; text: string } }
  | { kind: "thinking_delta"; data: { index: number; text: string } }
  /** Markdown parcial do bloco atual, renderizado a partir dos primeiros `len` bytes do texto. */
  | { kind: "stream_html"; data: { index: number; thinking: boolean; len: number; html: string } }
  /** Estimativa de tokens de raciocínio (quando o texto do thinking não é exibido). */
  | { kind: "thinking_tokens"; data: { estimated: number } }
  | { kind: "block_stop"; data: { index: number } }
  /** Item finalizado: substitui o item de mesma `key` (o card da ferramenta ganha o resultado). */
  | { kind: "item"; data: { key: string; item: Item } }
  | { kind: "permission"; data: PermissionView }
  | { kind: "permission_cancelled"; data: { request_id: string } }
  | { kind: "result"; data: ResultView }
  | { kind: "rate_limit"; data: { status: string; limit_type: string | null; resets_at: number | null; utilization: number | null } }
  /**
   * Sinal de vida de um sub-agente (`Task`) em andamento, por `parent` = `tool_use_id` da
   * chamada. Vem sem deltas de propósito: só linha finalizada (ver `commands/chat.rs`).
   */
  | { kind: "subagent"; data: { parent: string; kind: string; name: string | null; text: string; is_error: boolean } }
  /** Aviso curto (`level`: info | warning | error). */
  | { kind: "notice"; data: { level: string; text: string } }
  | { kind: "stderr"; data: { line: string } }
  /** O processo terminou (sempre o último evento da sessão). */
  | { kind: "exited"; data: { code: number | null; stderr: string[] } };

/** Payload do evento `chat-event`. */
export interface ChatEventMsg {
  tab_id: string;
  event: ChatEvent;
}

/* =============================================================================================
   Respostas de comandos
   ============================================================================================= */

/** Resposta do `chat_start`. */
export interface StartInfo {
  session_id: string | null;
  model: string | null;
  permission_mode: string | null;
  pid: number | null;
  bypass_allowed: boolean;
  /** Conta cujo plano a conversa consome: a dona da pasta, ou a que emprestou o plano. */
  billing_account: string;
  /** Plano emprestado: quando o token emprestado expira (ms). `null` = plano da própria conta. */
  billing_expires_ms: number | null;
}

/** Slash command ou skill para o menu `/` do composer. */
export interface CommandView {
  name: string;
  description: string;
  argument_hint: string;
  /** `command` | `skill`. */
  kind: string;
}

/** Modelo para o seletor (vem do `initialize` do CLI). */
export interface ModelView {
  /** Valor para `--model`/`set_model` (`default`, `opus`, `haiku`...). */
  value: string;
  display_name: string;
  description: string;
  resolved: string | null;
  effort_levels: string[];
}

/** Arquivo ou pasta do projeto, para o menu `@`. */
export interface FileHit {
  path: string;
  is_dir: boolean;
}

/** Imagem de uma mensagem do histórico (`chat_message_images`). */
export interface ImageData {
  media_type: string;
  /** Base64 **sem** o prefixo `data:`. */
  data: string;
}

/** Estado atual da aba no backend (`chat_state`), para a UI se ressincronizar. */
export interface ChatStateView {
  alive: boolean;
  busy: boolean;
  session_id: string | null;
  model: string | null;
  permission_mode: string | null;
  pending: PermissionView[];
}

/* =============================================================================================
   Estado só do front
   ============================================================================================= */

/** Imagem anexada no composer. */
export interface ImageAtt {
  media_type: string;
  /** Base64 sem prefixo — é o que vai para o backend. */
  data: string;
  /** `data:` URL para a miniatura e para o visualizador (não vai para o backend). */
  url: string;
  name: string;
}

/** Mensagem aguardando o fim do turno atual. */
export interface Outgoing {
  id: number;
  text: string;
  images: ImageAtt[];
}

/** Bloco da resposta em streaming. */
export interface LiveBlock {
  index: number;
  thinking: boolean;
  /** Texto cru recebido até agora. */
  raw: string;
  /** Último markdown renderizado pelo backend e quantos bytes de `raw` ele cobre. */
  html: { len: number; html: string } | null;
}

/** Item exibido na lista, com a chave usada para atualizá-lo (ex.: card da ferramenta). */
export interface Entry {
  key: string;
  item: Item;
}

/** Uma linha do que um sub-agente fez, para a cauda ao vivo do cartão `Task`. */
export interface SubagentStep {
  /** `text` | `tool` | `tool_result`. */
  kind: string;
  name: string | null;
  text: string;
  is_error: boolean;
}

/**
 * Estado ao vivo de UM sub-agente, por `tool_use_id`.
 *
 * `steps` é uma CAUDA limitada ([`SUBAGENT_TAIL`]): a transcrição completa já está no disco e
 * tem aba própria, então guardar tudo aqui seria pagar memória por dado duplicado.
 */
export interface SubagentLive {
  steps: SubagentStep[];
  /** Quantas linhas chegaram no total (a cauda esconde as antigas, o contador não). */
  count: number;
  /** Ferramenta que está rodando agora (última `tool` sem `tool_result` depois dela). */
  running: string | null;
  /** Já houve algum resultado de erro. */
  failed: boolean;
  /** Quando o primeiro passo chegou (ms). Dá a duração ao vivo antes de o disco saber dela. */
  startedAt: number;
}

/** Quantas linhas do sub-agente ficam na memória por cartão. */
export const SUBAGENT_TAIL = 12;

/* =============================================================================================
   Mapa de agentes (`chat_agents_map`, `src-tauri/src/commands/chat/agents.rs`)
   ============================================================================================= */

/** Tokens de um agente, somados por mensagem (deduplicados por `message.id` no backend). */
export interface AgentTokens {
  input: number;
  output: number;
  cache_read: number;
  cache_write: number;
}

/** Um sub-agente, como o disco o conhece. */
export interface AgentNode {
  agent_id: string;
  /** Chamada `Agent`/`Task` que o criou — liga o nó ao cartão e ao estado ao vivo. */
  tool_use_id: string;
  /** `agentId` do sub-agente pai; `null` = filho direto da conversa. */
  parent_agent_id: string | null;
  depth: number;
  agent_type: string;
  description: string;
  model: string | null;
  started: string | null;
  ended: string | null;
  duration_ms: number | null;
  tokens: AgentTokens;
  messages: number;
  tool_calls: number;
  finished: boolean;
  /** `.jsonl` do sub-agente (abre a transcrição). */
  path: string;
}

export interface AgentsMap {
  root: {
    model: string | null;
    /** Tokens EM CONTEXTO: entrada + cache lido + cache gravado da última mensagem. */
    context_tokens: number;
    started: string | null;
    ended: string | null;
  };
  agents: AgentNode[];
}

/** Total de tokens de um agente (o que ele consumiu, cache incluído). */
export function totalTokens(t: AgentTokens): number {
  return t.input + t.output + t.cache_read + t.cache_write;
}

/** "42 s", "1 min 14 s", "1 h 3 min". */
export function fmtDuracao(ms: number | null | undefined): string {
  if (ms == null || ms < 0) return "—";
  const s = Math.round(ms / 1000);
  if (s < 60) return `${s} s`;
  const m = Math.floor(s / 60);
  if (m < 60) return s % 60 ? `${m} min ${s % 60} s` : `${m} min`;
  return `${Math.floor(m / 60)} h ${m % 60} min`;
}

/** Processo que terminou. */
export interface ExitInfo {
  code: number | null;
  stderr: string[];
}

/** Aviso de limite do plano (só quando não está `allowed`). */
export interface RateInfo {
  status: string;
  limit_type: string | null;
  resets_at: number | null;
  utilization: number | null;
}

/* =============================================================================================
   Ajudantes de texto
   ============================================================================================= */

/** Rótulo em português de um modo de permissão. */
export function modeLabel(m: string): string {
  switch (m) {
    case "default":
    case "manual":
      return "Pedir permissão";
    case "acceptEdits":
      return "Aceitar edições";
    case "plan":
      return "Plan mode";
    case "bypassPermissions":
      return "Bypass (sem permissões)";
    case "dontAsk":
      return "Não perguntar";
    case "auto":
      return "Automático";
    default:
      return "Modo";
  }
}

/** Modos de permissão na ordem do `Shift+Tab`. */
export function modeCycle(bypass: boolean): string[] {
  const v = ["default", "acceptEdits", "plan"];
  if (bypass) v.push("bypassPermissions");
  return v;
}

/** "1,2 mil" / "34 mil" / "1,5 mi" — porte de `fmt_tokens` do Leptos. */
export function fmtTokens(n: number): string {
  if (n < 1000) return String(n);
  if (n < 1_000_000) return `${(n / 1000).toFixed(1).replace(/\.0$/, "")} mil`.replace(".", ",");
  return `${(n / 1_000_000).toFixed(1)} mi`.replace(".", ",");
}

/** Escapa texto para HTML (avisos montados no front, cauda crua do streaming). */
export function esc(s: string): string {
  return s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
}

/**
 * Assinatura barata de um item: muda quando o conteúdo muda. Entra na `key` da lista, do mesmo
 * jeito que no `<For>` do Leptos, para o React remontar o item quando o backend o substitui
 * (ex.: o card da ferramenta ganhando o resultado).
 */
export function signature(it: Item): string {
  switch (it.kind) {
    case "user":
      return `0:${it.html.length}:${it.images}`;
    case "assistant":
      return `1:${it.html.length}`;
    case "thinking":
      return `2:${it.html.length}`;
    case "tool":
      return `3:${it.input_html.length}:${it.summary.length}:${it.result ? `${it.result.html.length}:${it.result.is_error}` : "-"}`;
    case "system":
      return `4:${it.html.length}`;
  }
}
