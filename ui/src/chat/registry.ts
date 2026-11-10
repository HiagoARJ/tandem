/**
 * Registro das lojas de chat abertas, por id de ABA.
 *
 * Existe para o Mapa de agentes em aba separada (`ui/src/agents/AgentsPage.tsx`) ler o estado AO
 * VIVO da conversa — sub-agentes rodando, passos, ferramenta em curso. Esse estado vive na loja
 * da aba de chat (uma por `ChatView`), e outra aba não tem como alcançá-la pelo contexto do
 * React. O `ChatView` se registra aqui ao montar e sai ao desmontar; o mapa assina o registro e
 * reage quando a aba de chat aparece ou fecha.
 *
 * Se a aba de chat fechar, o mapa simplesmente cai para o que está no disco.
 */

import { useSyncExternalStore } from "react";
import type { ChatStore } from "./store";

const lojas = new Map<number, ChatStore>();
const ouvintes = new Set<() => void>();

function avisar() {
  for (const f of ouvintes) f();
}

/** Registra a loja da aba `tab`. Devolve a função que desfaz (chame no cleanup do efeito). */
export function registrarLoja(tab: number, store: ChatStore): () => void {
  lojas.set(tab, store);
  avisar();
  return () => {
    // Só tira se ainda for ESTA loja: o StrictMode monta duas vezes em desenvolvimento.
    if (lojas.get(tab) === store) {
      lojas.delete(tab);
      avisar();
    }
  };
}

/** A loja da aba de chat `tab`, ou `null` (não informada, ou a aba já fechou). */
export function useLojaDaAba(tab: number | undefined): ChatStore | null {
  return useSyncExternalStore(
    (f) => {
      ouvintes.add(f);
      return () => ouvintes.delete(f);
    },
    () => (tab == null ? null : (lojas.get(tab) ?? null)),
  );
}
