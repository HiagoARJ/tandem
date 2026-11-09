/**
 * Aba **somente leitura** com a transcrição de um sub-agente (ferramenta `Task`).
 * Porte de `ui-leptos/src/chat/subagent.rs`.
 *
 * O CLI grava cada sub-agente em `projects/<proj>/<sessionId>/subagents/agent-<id>.jsonl`, com
 * um `.meta.json` ao lado (tipo do agente, descrição e o `toolUseId` da chamada `Task`). Como
 * ali **todas** as linhas são `isSidechain`, o backend detecta a pasta `subagents` e inclui
 * essas linhas na transcrição (`src-tauri/src/commands/sessions.rs`).
 *
 * Não há composer nem processo: o sub-agente já terminou, ou está rodando dentro da conversa
 * principal, que é quem fala com o CLI.
 *
 * ===== POR QUE ELA TAMBÉM MONTA UMA LOJA DE CHAT =====
 * Os componentes da transcrição (`ItemView`, `ToolCard`) leem `busy`, `subagents` e
 * `sessionPath` do contexto da aba. Em vez de duplicar a transcrição numa versão "sem
 * contexto", a aba de sub-agente monta uma loja vazia e só usa a lista: `busy` fica `false`
 * (nada roda aqui), `subagents` fica vazio (não há sub-agente de sub-agente nos cards) e a
 * transcrição recebe `readOnly`, que troca as miniaturas de imagem por um selo — reler imagem
 * do `.jsonl` de um sub-agente exigiria o `uuid` da mensagem, que a aba não tem por que
 * conhecer.
 */

import { motion } from "motion/react";
import { Bot, FolderOpen, RefreshCw, TriangleAlert } from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { toast } from "sonner";
import { cn } from "../lib/cn";
import { api, errMsg, events, listen } from "../lib/tauri";
import type { SessionsChanged } from "../lib/types";
import { pop } from "../lib/motion";
import { Badge } from "../components/Badge";
import { IconButton } from "../components/Button";
import { SkeletonRows } from "../components/Glass";
import { Tooltip } from "../components/Tooltip";
import { chatApi, ensureSyntaxCss } from "./api";
import { ChatCtx } from "./context";
import { createChat, type ChatStore } from "./store";
import { TranscriptList } from "./Transcript";
import type { Entry } from "./types";
import "./chat.css";

export function SubagentView({ path, label }: { path: string; label: string }) {
  // Loja vazia só para o contexto da transcrição existir (ver o comentário do topo). `tab: -1`
  // nunca casa com uma aba de verdade, então nada daqui mexe em `setBusy`/`retitle`.
  const [store] = useState<ChatStore>(() => createChat({ tab: -1, account: "", project: "", session: null }));
  const [entries, setEntries] = useState<Entry[]>([]);
  const [carregando, setCarregando] = useState(true);
  const [erro, setErro] = useState<string | null>(null);
  // O arquivo cresce enquanto o sub-agente roda: a recarga precisa do caminho atual.
  const arquivo = useRef(path);
  arquivo.current = path;

  const carregar = useCallback(() => {
    setCarregando(true);
    void chatApi
      .transcript(arquivo.current)
      .then((t) => {
        setEntries(t.items.map((item, i) => ({ key: `sa${i}`, item })));
        setErro(null);
      })
      .catch((e) => setErro(errMsg(e)))
      .finally(() => setCarregando(false));
  }, []);

  useEffect(() => {
    ensureSyntaxCss();
    carregar();
  }, [carregar]);

  // Enquanto o sub-agente roda, o `.jsonl` cresce: recarrega quando o vigia do disco avisar.
  useEffect(() => {
    const p = listen<SessionsChanged>(events.SESSIONS_CHANGED, (e) => {
      const norm = (x: string) => x.replace(/\//g, "\\").toLowerCase();
      if (e.paths.some((q) => norm(q) === norm(arquivo.current))) carregar();
    });
    return () => void p.then((un) => un()).catch(() => undefined);
  }, [carregar]);

  const abrirPasta = () => {
    const dir = path.replace(/[\\/][^\\/]*$/, "");
    void api.revealPath(dir).catch((e) => toast.error("Abrir a pasta", { description: errMsg(e) }));
  };

  return (
    // Mesmo contrato de rolagem do chat: `layer` + `min-h-0` em todo flex do caminho.
    <ChatCtx.Provider value={store}>
      <div className="layer flex h-full min-h-0 flex-col">
        <header className="flex shrink-0 items-center gap-2 border-b border-line px-4 py-2.5">
          <span className="flex h-6 w-6 shrink-0 items-center justify-center rounded-sm bg-acc-soft text-acc-text">
            <Bot size={14} />
          </span>
          {/* O título e o selo ficam num bloco `flex-1 min-w-0`: sem isso o espaçador e o
              caminho comiam a largura e o nome do agente virava "Explo…". */}
          <div className="flex min-w-0 flex-1 items-center gap-2">
            <strong className="ellipsis min-w-0 text-base text-fg">{label}</strong>
            <Badge tone="neutral">somente leitura</Badge>
          </div>
          <Tooltip content={path}>
            {/* `direction: rtl` mostra o FIM do caminho, que é a parte que identifica o arquivo. */}
            <code className="ellipsis max-w-[34ch] shrink text-xs text-muted" style={{ direction: "rtl" }}>
              {path}
            </code>
          </Tooltip>
          <Tooltip content="Abrir a pasta no Explorer">
            <IconButton icon={FolderOpen} label="Abrir a pasta" tone="outline" size={28} onClick={abrirPasta} />
          </Tooltip>
          <Tooltip content="Recarregar a transcrição">
            <IconButton icon={RefreshCw} label="Recarregar" tone="outline" size={28} onClick={carregar} className={cn(carregando && "spin-slow")} />
          </Tooltip>
        </header>

        <div className="min-h-0 flex-1 overflow-x-hidden overflow-y-auto py-4 pb-8">
          {carregando && entries.length === 0 && (
            <motion.div initial={{ opacity: 0 }} animate={{ opacity: 1 }} transition={pop} className="mx-auto w-full max-w-[880px] px-6">
              <SkeletonRows rows={8} />
            </motion.div>
          )}
          {erro && (
            <div className="mx-auto mb-3 w-full max-w-[880px] px-6">
              <div role="alert" className="flex items-start gap-2 rounded-md border border-danger-text/35 bg-danger-soft px-3 py-2 text-sm text-danger-text">
                <TriangleAlert size={14} className="mt-0.5 shrink-0" />
                <span className="min-w-0">Não deu para ler: {erro}</span>
              </div>
            </div>
          )}
          <TranscriptList entries={entries} readOnly />
        </div>
      </div>
    </ChatCtx.Provider>
  );
}
