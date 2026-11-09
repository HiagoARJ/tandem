/**
 * Contexto da aba de chat: dá a loja daquela aba para qualquer componente abaixo do `ChatView`.
 *
 * Existe para que CADA componente assine só a fatia que usa (`useChat(s => s.busy)`) em vez de
 * receber tudo por prop. Sem isso, um `text_delta` (que chega por token) trocaria a prop de
 * centenas de itens da transcrição e re-renderizaria todos eles — o motivo de a transcrição
 * conseguir ficar sob `React.memo` é justamente este.
 */

import { createContext, useContext } from "react";
import { useStore } from "zustand";
import type { ChatState, ChatStore } from "./store";

export const ChatCtx = createContext<ChatStore | null>(null);

/** A loja da aba atual. Lança se usado fora do `ChatView` (é erro de programação, não de dado). */
export function useChatStore(): ChatStore {
  const s = useContext(ChatCtx);
  if (!s) throw new Error("useChatStore fora de um <ChatCtx.Provider>");
  return s;
}

/** Assina uma fatia do estado da aba. */
export function useChat<T>(seletor: (s: ChatState) => T): T {
  return useStore(useChatStore(), seletor);
}

/** Lê o estado sem assinar (para dentro de handler e de efeito). */
export function useChatActions(): ChatState {
  return useChatStore().getState();
}
