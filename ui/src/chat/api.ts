/**
 * Comandos `chat_*` do backend e o roteamento do evento `chat-event` para a aba certa.
 * Porte de `ui-leptos/src/chat/api.rs`.
 *
 * Duas coisas resolvidas aqui, e por isso este arquivo existe em vez de crescer `lib/tauri.ts`
 * (que é compartilhado com o agente do painel de consumo):
 *
 * 1. **Um ouvinte só.** O Tauri entrega `chat-event` a quantos ouvintes houver; com N abas
 *    abertas, N ouvintes recebendo tudo e filtrando por `tab_id` é desperdício (e cada delta de
 *    texto chega N vezes). Aqui há **um** `listen` global e um mapa `tab_id -> callback`; cada
 *    aba entra em [`subscribe`] e sai em [`unsubscribe`].
 * 2. **CSS do realce de código.** O `syntect` manda o CSS por comando (`syntax_css`), e ele
 *    precisa estar no documento para `pre.code` sair colorido. [`ensureSyntaxCss`] injeta uma
 *    única `<style>` no `<head>`, uma vez por processo. O CSS chega pronto para este motor de
 *    temas: escopado em `data-mode` e dentro da camada `tandem-syntax`, que o `chat.css` vence.
 */

import { invoke, listen } from "../lib/tauri";
import type { Item, SubagentInfo, Transcript } from "../lib/types";
import type { AgentsMap, ChatEvent, ChatEventMsg, ChatStateView, CommandView, FileHit, ImageAtt, ImageData, ModelView, PermissionView, StartInfo } from "./types";

/** Nome do evento Tauri (`src-tauri/src/commands/chat.rs`, `events::CHAT_EVENT`). */
export const CHAT_EVENT = "chat-event";

/* =============================================================================================
   Roteamento do `chat-event`
   ============================================================================================= */

const rotas = new Map<string, (ev: ChatEvent) => void>();
/** Promessa do `listen` global. Criada na primeira inscrição e nunca cancelada: o ouvinte vive
 *  o processo inteiro, e o mapa vazio já é o "ninguém ouvindo". */
let ouvindo: Promise<unknown> | null = null;

/** Passa a receber os eventos da aba `tabId`. */
export function subscribe(tabId: string, f: (ev: ChatEvent) => void): void {
  rotas.set(tabId, f);
  if (!ouvindo) {
    ouvindo = listen<ChatEventMsg>(CHAT_EVENT, (m) => {
      // Lê o callback antes de chamar: ele pode se desinscrever durante a chamada.
      rotas.get(m.tab_id)?.(m.event);
    });
  }
}

export function unsubscribe(tabId: string): void {
  rotas.delete(tabId);
}

/* =============================================================================================
   CSS do realce de código
   ============================================================================================= */

const SYNTAX_STYLE_ID = "tandem-syntax-css";
let syntaxPedido = false;

/**
 * Garante o `<style>` com as regras do `syntect` no documento. Idempotente: a primeira chamada
 * busca e injeta, as outras não fazem nada. Falha em silêncio — sem o realce o código ainda
 * aparece, só em uma cor.
 */
export function ensureSyntaxCss(): void {
  if (syntaxPedido || typeof document === "undefined") return;
  syntaxPedido = true;
  void invoke<string>("syntax_css")
    .then((css) => {
      if (!css || document.getElementById(SYNTAX_STYLE_ID)) return;
      const el = document.createElement("style");
      el.id = SYNTAX_STYLE_ID;
      el.textContent = css;
      document.head.appendChild(el);
    })
    .catch(() => {
      // Deixa tentar de novo numa próxima montagem (pode ter sido uma corrida no arranque).
      syntaxPedido = false;
    });
}

/* =============================================================================================
   Comandos
   ============================================================================================= */

export const chatApi = {
  /** Sobe o processo do Claude para a aba. `resume` = id da conversa existente. */
  start: (a: {
    tab_id: string;
    account: string;
    cwd: string;
    resume?: string | null;
    model?: string | null;
    permission_mode?: string | null;
    effort?: string | null;
    title?: string | null;
    /** Conta cujo plano usar, sem sair da pasta (e do histórico) desta conversa. */
    billing_account?: string | null;
  }) =>
    invoke<StartInfo>("chat_start", {
      tab_id: a.tab_id,
      account: a.account,
      cwd: a.cwd,
      resume: a.resume ?? null,
      model: a.model ?? null,
      permission_mode: a.permission_mode ?? null,
      effort: a.effort ?? null,
      title: a.title ?? null,
      billing_account: a.billing_account ?? null,
    }),

  /** Envia texto e imagens. Devolve o item do usuário já renderizado. */
  send: (tab_id: string, text: string, images: ImageAtt[]) =>
    // Só `media_type` e `data` interessam ao backend; `url`/`name` são da miniatura.
    invoke<Item>("chat_send", { tab_id, text, images: images.map((i) => ({ media_type: i.media_type, data: i.data })) }),

  /** `decision`: `{type: "allow" | "allow_always" | "deny" | "answers" | "approve_plan" | "keep_planning", ...}`. */
  permission: (tab_id: string, request_id: string, decision: Record<string, unknown>) =>
    invoke<void>("chat_permission", { tab_id, request_id, decision }),

  interrupt: (tab_id: string) => invoke<void>("chat_interrupt", { tab_id }),
  setMode: (tab_id: string, mode: string) => invoke<void>("chat_set_mode", { tab_id, mode }),
  setModel: (tab_id: string, model: string | null) => invoke<void>("chat_set_model", { tab_id, model }),
  setEffort: (tab_id: string, effort: string | null) => invoke<void>("chat_set_effort", { tab_id, effort }),
  close: (tab_id: string) => invoke<void>("chat_close", { tab_id }),
  state: (tab_id: string) => invoke<ChatStateView | null>("chat_state", { tab_id }),

  /** Slash commands e skills. Pode sondar o CLI (processo só com `initialize`, sem gastar tokens). */
  commands: (tab_id: string, account: string, cwd: string) => invoke<CommandView[]>("chat_commands", { tab_id, account, cwd }),
  models: (tab_id: string, account: string, cwd: string) => invoke<ModelView[]>("chat_models", { tab_id, account, cwd }),
  bypassAllowed: (account: string) => invoke<boolean>("chat_bypass_allowed", { account }),
  /** "Aprovar sozinho em bypass": o app responde aos pedidos que o CLI ainda faz nesse modo. */
  bypassAuto: () => invoke<boolean>("chat_bypass_auto_get"),
  setBypassAuto: (enabled: boolean) => invoke<boolean>("chat_bypass_auto_set", { enabled }),

  /** Arquivos do projeto para o menu `@` (busca difusa, respeita `.gitignore`). */
  listFiles: (cwd: string, query: string, limit = 30) => invoke<FileHit[]>("list_files", { cwd, query, limit }),

  /** Transcrição salva, com os cards de edição em diff. */
  history: (path: string) => invoke<Transcript>("chat_history", { path }),

  /** Transcrição simples (reserva, quando `chat_history` falha). */
  transcript: (path: string) => invoke<Transcript>("load_transcript", { path }),

  subagents: (session_path: string) => invoke<SubagentInfo[]>("list_subagents", { session_path }),

  /**
   * Imagens (base64) de uma mensagem do histórico, sob demanda.
   *
   * Por `uuid` da linha (anexo da mensagem, no JSON ou referenciado por caminho no disco) ou por
   * `tool_use_id` (imagem aninhada no `tool_result`, caso do `Read` de um `.png`). O caminho do
   * arquivo é resolvido no BACKEND a partir do próprio transcript — a UI nunca manda caminho.
   */
  messageImages: (a: { path: string; uuid?: string; tool_use_id?: string }) =>
    invoke<ImageData[]>("chat_message_images", { path: a.path, uuid: a.uuid ?? null, tool_use_id: a.tool_use_id ?? null }),

  /**
   * Mapa de agentes da conversa: raiz + sub-agentes com duração, tokens (deduplicados por
   * `message.id`) e modelo, lidos do disco. O estado AO VIVO vem do `chat-event`, não daqui.
   */
  agentsMap: (path: string) => invoke<AgentsMap>("chat_agents_map", { path }),

  /** Abre o diálogo nativo de salvar e grava a imagem. `null` = o usuário cancelou. */
  saveImage: (media_type: string, data: string, suggested_name: string) =>
    invoke<string | null>("chat_save_image", { media_type, data, suggested_name }),
};

/** Reexportado para quem só precisa do tipo do pedido pendente. */
export type { PermissionView };
