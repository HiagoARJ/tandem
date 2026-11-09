/**
 * ===== LUGAR DO CHAT (leva 2) =====
 *
 * Este arquivo é o ponto de entrada do chat. Hoje é um marcador; quem porta é o agente do chat.
 *
 * O QUE PORTAR: `ui-leptos/src/chat/` (mod.rs, transcript.rs, composer.rs, permission.rs,
 * subagent.rs, api.rs, types.rs) e `ui-leptos/styles/chat.css`.
 *
 * CONTRATO QUE A FUNDAÇÃO OFERECE
 * - props: exatamente as que a aba passa (`tab`, `account`, `project`, `session`). O `tab` é o id
 *   da aba, e serve para duas coisas:
 *   1. `useApp.getState().setBusy(tab, true | false)` — liga e desliga o pulso na aba e o
 *      "gerando resposta…" da barra de status. **Chame nos dois sentidos**, inclusive no erro;
 *   2. `useApp.getState().retitle(tab, { kind: "chat", target })` — quando o CLI gerar o título
 *      da conversa, para a aba deixar de ser "Nova conversa".
 * - acento da conta: ponha `style={{ ["--acc" as string]: colorOf(account) }}` no contêiner raiz
 *   da visão. Tudo dentro (borda da conversa, bolha do usuário, brilhos) herda, e aí basta usar
 *   as utilidades `bg-acc-soft`, `text-acc-text`, `border-acc-line`.
 * - vidro: `glass-2` no painel da transcrição e no compositor. **Nunca** `glass-*` numa mensagem
 *   individual: a transcrição rola, e `backdrop-filter` por mensagem trava a rolagem. Mensagem
 *   usa `bg-surface-2` ou `bg-acc-soft`.
 * - movimento: `src/lib/motion.ts`. Mensagem nova entrando → `rowVariants` + `slide`;
 *   ferramenta que expande → `collapseVariants` + `reflow`; diálogo de permissão → `Modal`.
 * - `html` e `input_html` de `Item` já vêm sanitizados do backend (`src-tauri/src/render.rs`):
 *   pode usar `dangerouslySetInnerHTML`. O CSS do realce de código vem de `api.syntaxCss()`.
 * - os tipos `Item`, `ToolResult` e `Transcript` já estão em `src/lib/types.ts`; os que faltarem
 *   (eventos de streaming, pedido de permissão) acrescente lá, no mesmo estilo.
 */

import { MessageSquare } from "lucide-react";
import type { SessionRef } from "../lib/types";
import { EmptyState } from "../components/Glass";

export interface ChatPageProps {
  /** Id da aba. Use com `setBusy` e `retitle` (ver o comentário no topo). */
  tab: number;
  account: string;
  project: string;
  session: SessionRef | null;
}

export function ChatPage({ account, project, session }: ChatPageProps) {
  return (
    <EmptyState
      icon={MessageSquare}
      title={session ? session.title : "Nova conversa"}
      description={`A visão de chat ainda não foi portada para React. Conta: ${account} · Pasta: ${project}`}
      plain
      className="layer h-full justify-center"
    />
  );
}
