/**
 * Ponto de entrada do chat. O porte de verdade está em `src/chat/**`:
 *
 * | arquivo                   | o que é                                                      |
 * |---------------------------|--------------------------------------------------------------|
 * | `chat/ChatView.tsx`       | a visão: cabeçalho, avisos, miolo rolável, cauda ao vivo      |
 * | `chat/store.ts`           | o estado da aba (porte da struct `Chat` de sinais do Leptos)  |
 * | `chat/Transcript.tsx`     | mensagens, raciocínio, cards de ferramenta com diff           |
 * | `chat/Permission.tsx`     | permissão, aprovação de plano e perguntas                     |
 * | `chat/Composer.tsx`       | entrada, menus `/` e `@`, imagens, seletores, fila            |
 * | `chat/ImageViewer.tsx`    | visualizador de imagem em tela cheia (o pedido novo)          |
 * | `chat/api.ts`             | comandos `chat_*` e roteamento do evento `chat-event`          |
 * | `chat/types.ts`           | tipos do `chat-event` e dos comandos                          |
 * | `chat/chat.css`           | estilo do HTML que o backend manda (markdown, código, diff)   |
 *
 * Esta página só repassa as props da aba — e existe para o `App.tsx` (compartilhado) não ter de
 * conhecer a estrutura interna do módulo de chat.
 */

import type { SessionRef } from "../lib/types";
import { ChatView } from "../chat/ChatView";

export interface ChatPageProps {
  /** Id da aba. A loja do chat usa com `setBusy` e `retitle` (ver `chat/store.ts`). */
  tab: number;
  account: string;
  project: string;
  session: SessionRef | null;
}

export function ChatPage({ tab, account, project, session }: ChatPageProps) {
  /**
   * **Sem `key` derivada da sessão, de propósito.** Uma conversa nova começa com
   * `session: null` e GANHA uma sessão quando o CLI grava o `.jsonl` (a loja chama `retitle`, e
   * a aba do `App` passa a trazer `session` preenchida). Se a `key` dependesse de
   * `session?.id`, essa mudança desmontaria a visão no meio da primeira resposta: a loja
   * morreria, o `chat_close` mataria o processo e a transcrição recém-escrita sumiria da tela.
   *
   * A identidade da visão é a ABA, e o `App` já a mantém com `key={t.id}`. `createChat` só lê
   * `session` na criação; daí em diante quem manda é a própria loja.
   */
  return <ChatView tab={tab} account={account} project={project} session={session} />;
}
