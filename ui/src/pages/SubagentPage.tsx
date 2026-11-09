/**
 * ===== LUGAR DA TRANSCRIÇÃO DE SUB-AGENTE (leva 2, agente do chat) =====
 *
 * Marcador. É a mesma transcrição do chat, só de leitura: porte junto com `ChatPage`, a partir de
 * `ui-leptos/src/chat/subagent.rs`. A aba já chega com `path` (o `.jsonl` em
 * `projects/<proj>/<sessionId>/subagents/`) e `label`.
 */

import { Bot } from "lucide-react";
import { EmptyState } from "../components/Glass";

export function SubagentPage({ path, label }: { path: string; label: string }) {
  return <EmptyState icon={Bot} title={label} description={`Transcrição de sub-agente ainda não portada. Arquivo: ${path}`} plain
      className="layer h-full justify-center" />;
}
