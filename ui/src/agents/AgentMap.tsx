/**
 * Mapa de agentes de uma conversa: a conversa (raiz) e os sub-agentes que ela disparou, ligados
 * por conectores, cada um com descrição, duração e tokens. Clicar num agente abre a transcrição
 * dele numa aba somente leitura — o mesmo que o botão do cartão `Agent` faz.
 *
 * Usado em dois lugares, com o mesmo componente:
 * - dentro da aba de chat, como a segunda "aba" da conversa (Conversa | Agentes);
 * - numa aba própria do app (`AgentsPage`), para ver ao lado de outra coisa.
 *
 * Os dados vêm de [`useAgentsMap`]: o disco dá duração, tokens e a árvore; a loja da aba de
 * chat dá o que está rodando agora.
 *
 * Regra de performance: os cartões moram dentro de área que rola, então **sem `glass-*`** neles
 * (fundo `surface-2`, como as mensagens).
 */

import { motion } from "motion/react";
import { Bot, CircleCheck, CircleX, Clock, ExternalLink, Hammer, Loader2, MessageSquare, Network, RefreshCw } from "lucide-react";
import type { CSSProperties } from "react";
import { cn } from "../lib/cn";
import { rowVariants, slide, stagger } from "../lib/motion";
import { useApp } from "../stores/app";
import { Badge } from "../components/Badge";
import { IconButton } from "../components/Button";
import { EmptyState, SkeletonRows } from "../components/Glass";
import { Tooltip } from "../components/Tooltip";
import type { ChatStore } from "../chat/store";
import { fmtDuracao, fmtTokens } from "../chat/types";
import { useAgentsMap, type NoMapa, type StatusAgente } from "./useAgentsMap";
import "./agents.css";

/** "claude-haiku-5-5" -> "haiku-5-5": o prefixo é igual em todos e só ocupa espaço. */
const modeloCurto = (m: string | null) => (m ? m.replace(/^claude-/, "") : null);

const ROTULO: Record<StatusAgente, string> = {
  rodando: "rodando",
  ok: "concluído",
  erro: "terminou com erro",
  terminou: "concluído",
};

function IconeStatus({ status, size = 14 }: { status: StatusAgente; size?: number }) {
  if (status === "rodando") return <Loader2 size={size} className="shrink-0 animate-spin text-acc-text" aria-hidden />;
  if (status === "erro") return <CircleX size={size} className="shrink-0 text-danger-text" aria-hidden />;
  return <CircleCheck size={size} className={cn("shrink-0", status === "ok" ? "text-ok-text" : "text-muted")} aria-hidden />;
}

/* =============================================================================================
   Um nó
   ============================================================================================= */

function CartaoAgente({ no, indice }: { no: NoMapa; indice: number }) {
  const open = useApp((s) => s.open);
  const abrir = () => {
    if (no.caminho) open({ kind: "subagent", ref: { path: no.caminho, label: [no.tipo, no.descricao].filter(Boolean).join(" · ") } });
  };
  const detalheTokens = no.tokensDetalhe
    ? `Entrada ${no.tokensDetalhe.input} · saída ${no.tokensDetalhe.output}\nCache lido ${no.tokensDetalhe.cache_read} · cache gravado ${no.tokensDetalhe.cache_write}`
    : "Ainda não gravado no disco";

  return (
    <motion.li
      className="mapa-ramo"
      data-vivo={no.status === "rodando"}
      variants={rowVariants}
      initial="initial"
      animate="animate"
      transition={{ ...slide, delay: stagger(indice) }}
    >
      <button
        type="button"
        onClick={abrir}
        disabled={!no.caminho}
        aria-label={`${no.descricao}, ${ROTULO[no.status]}${no.caminho ? ". Abrir a transcrição" : ""}`}
        title={no.caminho ? "Abrir a transcrição deste agente" : "A transcrição ainda não foi gravada no disco"}
        className={cn(
          "press group flex w-full max-w-[520px] min-w-0 flex-col gap-1.5 rounded-lg border bg-surface-2 px-3 py-2.5 text-left transition-colors",
          "enabled:cursor-pointer enabled:hover:bg-surface-3 disabled:cursor-default",
          no.status === "rodando" ? "border-acc-line" : no.status === "erro" ? "border-danger-text/45" : "border-line",
        )}
      >
        {/* Linha 1: estado + descrição + atalho da transcrição */}
        <span className="flex min-w-0 items-center gap-2">
          <IconeStatus status={no.status} />
          <span className="ellipsis min-w-0 flex-1 text-base font-semibold text-fg">{no.descricao}</span>
          {no.caminho && <ExternalLink size={13} className="shrink-0 text-muted opacity-0 transition-opacity group-hover:opacity-100 group-focus-visible:opacity-100" aria-hidden />}
        </span>
        {/* Linha 2: tipo e modelo */}
        <span className="flex min-w-0 flex-wrap items-center gap-1.5 text-xs text-muted">
          {no.tipo && <Badge tone="acc">{no.tipo}</Badge>}
          {no.modelo && (
            <span className="font-mono" title={no.modelo}>
              {modeloCurto(no.modelo)}
            </span>
          )}
        </span>
        {/* Linha 3: os números */}
        <span className="tabular flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-fg-2">
          <span className="flex items-center gap-1" title="Duração">
            <Clock size={12} className="text-muted" aria-hidden />
            {fmtDuracao(no.duracaoMs)}
          </span>
          <Tooltip content={detalheTokens}>
            <span className="flex items-center gap-1">
              <Network size={12} className="text-muted" aria-hidden />
              {no.tokens != null ? `${fmtTokens(no.tokens)} tokens` : "— tokens"}
            </span>
          </Tooltip>
          {no.ferramentas != null && (
            <span className="flex items-center gap-1" title="Chamadas de ferramenta">
              <Hammer size={12} className="text-muted" aria-hidden />
              {no.ferramentas} ferramenta{no.ferramentas === 1 ? "" : "s"}
            </span>
          )}
        </span>
        {/* Linha 4, só ao vivo: o que está fazendo agora */}
        {no.status === "rodando" && (
          <span className="flex min-w-0 items-center gap-1.5 text-xs text-acc-text">
            <span className="pulse-dot inline-block h-1.5 w-1.5 shrink-0 rounded-full bg-current" aria-hidden />
            <span className="ellipsis min-w-0">{no.rodando ? `Rodando ${no.rodando}…` : "Trabalhando…"}</span>
            {no.passos > 0 && <span className="tabular shrink-0 text-muted">· {no.passos} passo(s)</span>}
          </span>
        )}
      </button>
      {no.filhos.length > 0 && (
        <ul className="mapa-ramos" aria-label={`Agentes criados por ${no.descricao}`}>
          {no.filhos.map((f, i) => (
            <CartaoAgente key={f.chave} no={f} indice={indice + i + 1} />
          ))}
        </ul>
      )}
    </motion.li>
  );
}

/* =============================================================================================
   O mapa
   ============================================================================================= */

export function AgentMap({
  store,
  sessionPath,
  account,
  onAbrirAba,
  className,
}: {
  /** Loja da aba de chat (estado ao vivo). `null` = só o disco. */
  store: ChatStore | null;
  sessionPath: string | null;
  account: string;
  /** Mostra o botão "abrir em aba separada" (só dentro do chat). */
  onAbrirAba?: () => void;
  className?: string;
}) {
  const cor = useApp((s) => s.colorOf(account));
  const d = useAgentsMap(store, sessionPath, account);

  const cabecalho = (
    <div className="flex flex-wrap items-center gap-2">
      <span className="flex h-7 w-7 shrink-0 items-center justify-center rounded-sm bg-acc-soft text-acc-text">
        <Network size={15} aria-hidden />
      </span>
      <h3 className="text-lg font-semibold text-fg">
        {d.total} agente{d.total === 1 ? "" : "s"}
        {d.rodando > 0 && <span className="text-acc-text"> · {d.rodando} rodando</span>}
      </h3>
      {d.total > 0 && <span className="text-sm text-muted">· clique num agente para ver a transcrição</span>}
      <span className="flex-1" />
      {onAbrirAba && <IconButton icon={ExternalLink} label="Abrir o mapa numa aba separada" tone="outline" size={28} onClick={onAbrirAba} />}
      <IconButton icon={RefreshCw} label="Recarregar do disco" tone="outline" size={28} onClick={d.recarregar} className={cn(d.carregando && "spin-slow")} />
    </div>
  );

  return (
    <div className={cn("mapa flex min-w-0 flex-col gap-4", className)} style={{ "--acc": cor } as CSSProperties}>
      {cabecalho}
      {d.erro && <div className="rounded-md border border-danger-text/35 bg-danger-soft px-3 py-2 text-sm text-danger-text">Não deu para ler os agentes do disco: {d.erro}</div>}

      {d.carregando && d.total === 0 ? (
        <SkeletonRows rows={4} />
      ) : d.total === 0 ? (
        <EmptyState
          icon={Bot}
          plain
          className="py-6"
          title="Nenhum agente nesta conversa"
          description={
            <>
              Quando o Claude delegar uma parte do trabalho a um sub-agente (a ferramenta <code className="rounded-xs bg-surface-3 px-1">Agent</code>), ele
              aparece aqui — rodando ao vivo, e depois com duração, tokens e a transcrição completa.
            </>
          }
        />
      ) : (
        <div className="mapa-corpo">
          {/* Raiz: a própria conversa */}
          <div className="flex w-full max-w-[260px] shrink-0 flex-col gap-1.5 rounded-lg border border-acc-line bg-acc-softer px-3 py-2.5">
            <span className="flex items-center gap-2">
              <MessageSquare size={14} className="shrink-0 text-acc-text" aria-hidden />
              <span className="text-base font-semibold text-fg">Conversa</span>
            </span>
            {d.raiz.modelo && (
              <span className="font-mono text-xs text-muted" title={d.raiz.modelo}>
                {modeloCurto(d.raiz.modelo)}
              </span>
            )}
            <span className="tabular text-xs text-fg-2" title="Entrada + cache lido + cache gravado da última mensagem">
              {d.raiz.contexto != null ? `${fmtTokens(d.raiz.contexto)} tokens em contexto` : "contexto ainda não medido"}
            </span>
          </div>
          <ul className="mapa-ramos" data-raiz="true" aria-label="Agentes da conversa">
            {d.arvore.map((no, i) => (
              <CartaoAgente key={no.chave} no={no} indice={i} />
            ))}
          </ul>
        </div>
      )}
    </div>
  );
}
