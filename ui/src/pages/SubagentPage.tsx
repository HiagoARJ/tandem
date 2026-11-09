/**
 * Ponto de entrada da aba de transcrição de sub-agente (ferramenta `Task`).
 *
 * É a mesma transcrição do chat, só de leitura. O porte está em `src/chat/SubagentView.tsx`
 * (a partir de `ui-leptos/src/chat/subagent.rs`); aqui só repassamos as props da aba.
 */

import { SubagentView } from "../chat/SubagentView";

export function SubagentPage({ path, label }: { path: string; label: string }) {
  // `key` pelo caminho: cada `.jsonl` é uma transcrição independente, com a própria carga.
  return <SubagentView key={path} path={path} label={label} />;
}
