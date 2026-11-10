/**
 * Dados do Mapa de agentes: o que o DISCO sabe, costurado com o que está acontecendo AGORA.
 *
 * Duas fontes, porque cada uma sabe uma metade:
 * - **disco** (`chat_agents_map`): duração, tokens (deduplicados por `message.id`), modelo,
 *   quantas ferramentas, e a ÁRVORE — `parentAgentId` liga o neto ao filho. Só existe depois que
 *   o CLI grava o `.jsonl` do sub-agente, e uma conversa nova nem tem `.jsonl` antes do 1º turno;
 * - **ao vivo** (a loja da aba de chat): quem está rodando agora, a ferramenta em curso, os
 *   passos, e o resultado do `Agent`/`Task` (ok ou erro) assim que ele volta.
 *
 * A chave que costura as duas é o `tool_use_id` da chamada `Agent`/`Task`. Um sub-agente que
 * ainda não chegou ao disco aparece do mesmo jeito, só sem os números que o disco dá.
 */

import { useEffect, useMemo, useRef, useState } from "react";
import { useStore } from "zustand";
import { createStore } from "zustand/vanilla";
import { events, listen } from "../lib/tauri";
import { touches, type Item, type SessionsChanged } from "../lib/types";
import { chatApi } from "../chat/api";
import type { ChatState, ChatStore } from "../chat/store";
import { totalTokens, type AgentNode, type AgentsMap, type AgentTokens, type SubagentLive } from "../chat/types";

/** Estado de um nó, do ponto de vista de quem lê o mapa. */
export type StatusAgente = "rodando" | "ok" | "erro" | "terminou";

export interface NoMapa {
  /** Chave estável para o React (o `agent_id` do disco, ou o `tool_use_id` antes dele). */
  chave: string;
  toolUseId: string;
  agentId: string | null;
  parentAgentId: string | null;
  descricao: string;
  tipo: string;
  modelo: string | null;
  /** Duração em ms. Para quem está rodando, conta até agora (o mapa re-renderiza a cada segundo). */
  duracaoMs: number | null;
  tokens: number | null;
  tokensDetalhe: AgentTokens | null;
  status: StatusAgente;
  /** Ferramenta rodando agora (só ao vivo). */
  rodando: string | null;
  /** Passos ao vivo, ou mensagens do disco. */
  passos: number;
  ferramentas: number | null;
  /** `.jsonl` do sub-agente; `null` enquanto ele não chegou ao disco. */
  caminho: string | null;
  filhos: NoMapa[];
}

export interface DadosDoMapa {
  carregando: boolean;
  erro: string | null;
  raiz: { modelo: string | null; contexto: number | null };
  /** Nós de primeiro nível; os netos estão em `filhos`. */
  arvore: NoMapa[];
  /** Quantos agentes há no total, em qualquer profundidade. */
  total: number;
  rodando: number;
  recarregar: () => void;
}

/** Loja vazia para quando não há aba de chat aberta: os hooks não podem ser condicionais. */
const VAZIA = createStore(() => ({ entries: [], subagentLive: {}, sessionPath: null, actualModel: null, lastResult: null }) as unknown as ChatState);

/** `Agent` e `Task` são o mesmo recurso: o CLI real chama de `Agent`, o antigo de `Task`. */
const ehAgente = (it: Item): it is Extract<Item, { kind: "tool" }> => it.kind === "tool" && (it.name === "Agent" || it.name === "Task");

/** Tipo do agente, que o backend grava em `data-agent-type` no HTML da entrada. */
export function tipoDaEntrada(inputHtml: string): string {
  return inputHtml.match(/data-agent-type="([^"]*)"/)?.[1] ?? "";
}

/** Intervalo mínimo entre duas leituras do disco (sub-agente escreve muito). */
const RELEITURA_MS = 1200;

export function useAgentsMap(store: ChatStore | null, sessionPathFora: string | null, conta: string): DadosDoMapa {
  const loja = store ?? VAZIA;
  const entries = useStore(loja, (s) => s.entries);
  const vivo = useStore(loja, (s) => s.subagentLive);
  const caminhoDaLoja = useStore(loja, (s) => s.sessionPath);
  const modeloVivo = useStore(loja, (s) => s.actualModel);
  const ultimo = useStore(loja, (s) => s.lastResult);
  // A loja ganha o caminho no fim do 1º turno de uma conversa nova; antes disso, o de fora.
  const caminho = caminhoDaLoja ?? sessionPathFora;

  const [disco, setDisco] = useState<AgentsMap | null>(null);
  const [carregando, setCarregando] = useState(!!caminho);
  const [erro, setErro] = useState<string | null>(null);
  const [pulso, setPulso] = useState(0);

  // Chamadas `Agent`/`Task` da conversa e quantas já têm resultado: quando muda, relê o disco.
  const chamadas = useMemo(() => entries.map((e) => e.item).filter(ehAgente), [entries]);
  const assinatura = `${Object.keys(vivo).sort().join(",")}|${chamadas.filter((c) => c.result).length}|${chamadas.length}`;

  /* ---- leitura do disco, com freio ------------------------------------------------------- */
  const ultimaLeitura = useRef(0);
  useEffect(() => {
    if (!caminho) {
      setCarregando(false);
      return;
    }
    let vivoAqui = true;
    const espera = Math.max(0, RELEITURA_MS - (Date.now() - ultimaLeitura.current));
    const t = window.setTimeout(() => {
      ultimaLeitura.current = Date.now();
      chatApi
        .agentsMap(caminho)
        .then((m) => {
          if (!vivoAqui) return;
          setDisco(m);
          setErro(null);
        })
        .catch((e) => vivoAqui && setErro(String(e)))
        .finally(() => vivoAqui && setCarregando(false));
    }, espera);
    return () => {
      vivoAqui = false;
      window.clearTimeout(t);
    };
  }, [caminho, assinatura, pulso]);

  // O sub-agente grava no disco enquanto roda: relê quando o vigia avisar deste `.jsonl`.
  useEffect(() => {
    if (!caminho) return;
    const p = listen<SessionsChanged>(events.SESSIONS_CHANGED, (e) => {
      // O `.jsonl` do sub-agente fica DENTRO da pasta da sessão; qualquer arquivo dela conta.
      const pasta = caminho.replace(/\.jsonl$/i, "").replace(/\//g, "\\").toLowerCase();
      const meu = touches(e, conta, caminho) || e.paths.some((q) => q.replace(/\//g, "\\").toLowerCase().startsWith(pasta));
      if (meu) setPulso((n) => n + 1);
    });
    return () => void p.then((un) => un()).catch(() => undefined);
  }, [caminho, conta]);

  // Relógio: nó rodando mostra duração crescendo, um segundo de cada vez.
  const algumRodando = Object.keys(vivo).length > 0;
  const [agora, setAgora] = useState(() => Date.now());
  useEffect(() => {
    if (!algumRodando) return;
    const t = window.setInterval(() => setAgora(Date.now()), 1000);
    return () => window.clearInterval(t);
  }, [algumRodando]);

  /* ---- costura ----------------------------------------------------------------------------- */
  return useMemo<DadosDoMapa>(() => {
    const porToolUse = new Map(chamadas.map((c) => [c.id, c]));
    const statusDe = (toolUseId: string, terminou: boolean, l: SubagentLive | undefined): StatusAgente => {
      if (l) return "rodando";
      const c = porToolUse.get(toolUseId);
      if (c?.result) return c.result.is_error ? "erro" : "ok";
      // Neto: a chamada dele está DENTRO da transcrição do pai, não na conversa principal,
      // então o resultado não chega aqui. Vale o `finished` que o CLI grava no `.meta.json`.
      return terminou ? "terminou" : "rodando";
    };
    const iso = (s: string | null) => (s ? Date.parse(s) : NaN);

    const nos: NoMapa[] = [];
    const vistos = new Set<string>();
    for (const a of disco?.agents ?? []) {
      const l = vivo[a.tool_use_id];
      const status = statusDe(a.tool_use_id, a.finished, l);
      vistos.add(a.tool_use_id);
      const inicio = iso(a.started);
      // Rodando: conta até agora a partir do primeiro registro do disco; se o disco ainda não
      // tem nenhum (o `.meta.json` chega antes da primeira linha do `.jsonl`), do início ao vivo.
      const desde = !Number.isNaN(inicio) ? inicio : l ? l.startedAt : NaN;
      nos.push(noDoDisco(a, status, l, status === "rodando" && !Number.isNaN(desde) ? Math.max(0, agora - desde) : a.duration_ms));
    }
    // Sub-agentes que o disco ainda não conhece: só existem ao vivo (ou só no cartão).
    for (const c of chamadas) {
      if (vistos.has(c.id)) continue;
      const l = vivo[c.id];
      nos.push({
        chave: c.id,
        toolUseId: c.id,
        agentId: null,
        parentAgentId: null,
        descricao: c.summary || "Sub-agente",
        tipo: tipoDaEntrada(c.input_html),
        modelo: null,
        duracaoMs: l ? Math.max(0, agora - l.startedAt) : null,
        tokens: null,
        tokensDetalhe: null,
        status: statusDe(c.id, !!c.result, l),
        rodando: l?.running ?? null,
        passos: l?.count ?? 0,
        ferramentas: null,
        caminho: null,
        filhos: [],
      });
    }

    // Árvore pelo `parentAgentId`. Pai que não aparece (fora de ordem, ou ainda não gravado):
    // o filho sobe para o primeiro nível em vez de sumir.
    const porAgente = new Map(nos.filter((n) => n.agentId).map((n) => [n.agentId!, n]));
    const arvore: NoMapa[] = [];
    for (const n of nos) {
      const pai = n.parentAgentId ? porAgente.get(n.parentAgentId) : undefined;
      if (pai && pai !== n) pai.filhos.push(n);
      else arvore.push(n);
    }

    const contextoVivo = ultimo ? ultimo.input_tokens + ultimo.cache_read_tokens + ultimo.cache_write_tokens : null;
    return {
      carregando,
      erro,
      raiz: { modelo: disco?.root.model ?? modeloVivo, contexto: contextoVivo ?? (disco ? disco.root.context_tokens : null) },
      arvore,
      total: nos.length,
      rodando: nos.filter((n) => n.status === "rodando").length,
      recarregar: () => setPulso((n) => n + 1),
    };
  }, [disco, vivo, chamadas, agora, carregando, erro, modeloVivo, ultimo]);
}

function noDoDisco(a: AgentNode, status: StatusAgente, l: SubagentLive | undefined, duracaoMs: number | null): NoMapa {
  return {
    chave: a.agent_id,
    toolUseId: a.tool_use_id,
    agentId: a.agent_id,
    parentAgentId: a.parent_agent_id,
    descricao: a.description || a.agent_type || a.agent_id,
    tipo: a.agent_type,
    modelo: a.model,
    duracaoMs,
    tokens: totalTokens(a.tokens),
    tokensDetalhe: a.tokens,
    status,
    rodando: l?.running ?? null,
    passos: l?.count ?? a.messages,
    ferramentas: a.tool_calls,
    caminho: a.path,
    filhos: [],
  };
}
