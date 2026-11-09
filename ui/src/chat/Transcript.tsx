/**
 * Itens da transcrição: mensagens, raciocínio colapsável, cards de ferramenta (com diff e saída
 * truncada) e avisos do sistema. Porte de `ui-leptos/src/chat/transcript.rs`.
 *
 * ===== DECISÃO: NÃO VIRTUALIZAMOS A LISTA (e `@tanstack/react-virtual` ficou de fora) =====
 * A tarefa pedia para avaliar virtualização. Avaliada e recusada, com motivo:
 *
 * 1. **A altura dos itens muda o tempo todo.** Um card de ferramenta expande (com altura
 *    animada), a saída longa abre em "ver mais", o item em streaming cresce a cada token e o
 *    backend SUBSTITUI itens pela chave (o card ganha o resultado depois). Um virtualizador vive
 *    de alturas medidas e em cache; cada uma dessas mudanças invalida a medição e produz o
 *    salto de rolagem clássico — e isso aconteceria justamente durante o streaming, que é o
 *    momento em que o usuário está olhando.
 * 2. **Brigaria com o auto-scroll.** O "cola no fim enquanto o usuário não rolar para cima"
 *    depende de `scrollHeight`/`scrollTop` reais. Com virtualização, `scrollHeight` é uma
 *    estimativa que muda a cada medição, e a cauda em streaming (bloco ao vivo + cartões de
 *    permissão) fica FORA da lista, logo fora do virtualizador.
 * 3. **O teto de 200 itens já resolve o problema que a virtualização resolveria.** A janela
 *    mostra as 200 entradas mais recentes e oferece "carregar anteriores"; é a mesma ordem de
 *    grandeza de nós que o `overscan` de um virtualizador deixaria no DOM, com zero custo de
 *    medição. Uma transcrição de 2 000 itens abre com 200 no DOM.
 *
 * Se um dia a lista precisar de virtualização de verdade (transcrição de 50 000 itens), o
 * caminho é virtualizar só o HISTÓRICO congelado (acima da marca d'água do último item vivo),
 * mantendo a cauda viva fora do virtualizador.
 *
 * ===== REGRAS DE ESTILO SEGUIDAS =====
 * - **Nenhum `glass-*` em item de lista.** A transcrição rola; `backdrop-filter` por mensagem
 *   vira uma camada de composição por mensagem e a rolagem trava. Mensagem usa `bg-surface-2` ou
 *   `bg-acc-soft` (é o que o briefing manda).
 * - Ícones só do `lucide-react`, tamanho em prop numérica. Nenhum glifo solto.
 */

import { AnimatePresence, motion } from "motion/react";
import { ChevronRight, CircleCheck, CircleX, Clock, ExternalLink, Image as ImageIcon, Loader2, TriangleAlert } from "lucide-react";
import { memo, useEffect, useMemo, useRef, useState } from "react";
import { cn } from "../lib/cn";
import { fullTime, relTime } from "../lib/format";
import { collapseVariants, reflow, rowVariants, slide, snappy, stagger, tap } from "../lib/motion";
import { subagentLabel, type Item, type SubagentInfo, type ToolResult } from "../lib/types";
import { useApp } from "../stores/app";
import { Badge } from "../components/Badge";
import { Button } from "../components/Button";
import { Tooltip } from "../components/Tooltip";
import { chatApi } from "./api";
import { useChat } from "./context";
import { thinkingIcon, toolIcon, toolLabel } from "./icons";
import { Thumb, type ChatImage } from "./ImageViewer";
import type { Entry, ImageData } from "./types";

/** Quantos itens aparecem de início (os mais recentes). Ver a decisão no topo do arquivo. */
const INICIAL = 200;
/** Acima disso a saída da ferramenta aparece cortada, com "ver mais". */
const CORTE_CHARS = 1_400;
const CORTE_LINHAS = 14;

/* =============================================================================================
   Lista
   ============================================================================================= */

export function TranscriptList({ entries, readOnly }: { entries: Entry[]; readOnly?: boolean }) {
  const [limite, setLimite] = useState(INICIAL);
  const inicio = Math.max(0, entries.length - limite);
  const escondidos = inicio;
  const visiveis = useMemo(() => entries.slice(inicio), [entries, inicio]);

  /**
   * A cascata vale só para a PRIMEIRA leva (a carga do histórico). Depois dela, item novo entra
   * sem atraso: uma resposta que acabou de chegar não pode esperar 240 ms para aparecer.
   */
  const cascata = useRef(true);
  useEffect(() => {
    if (!cascata.current || entries.length === 0) return;
    const id = window.setTimeout(() => {
      cascata.current = false;
    }, 60);
    return () => window.clearTimeout(id);
  }, [entries.length]);

  return (
    <div className="mx-auto flex w-full max-w-[880px] flex-col gap-2.5 px-6">
      {escondidos > 0 && (
        <div className="flex justify-center py-1">
          <Button variant="subtle" size="xs" onClick={() => setLimite((l) => l + INICIAL)}>
            carregar anteriores ({escondidos})
          </Button>
        </div>
      )}
      {/* `initial={false}`: ao voltar para a aba, a lista já montada não re-anima tudo.
          Sem `layout` nos itens de propósito — `layout` em 200 nós mede todos a cada quadro. */}
      <AnimatePresence initial={false}>
        {visiveis.map((e, i) => (
          <motion.div
            key={e.key}
            variants={rowVariants}
            initial="initial"
            animate="animate"
            exit="exit"
            transition={{ ...slide, delay: cascata.current ? stagger(i) : 0 }}
            className="min-w-0"
          >
            <ItemView item={e.item} entryKey={e.key} readOnly={readOnly} />
          </motion.div>
        ))}
      </AnimatePresence>
    </div>
  );
}

/* =============================================================================================
   Pedaços comuns
   ============================================================================================= */

/** Autor + hora. A hora só aparece no hover (`group-hover`), com a data cheia na dica. */
function Meta({ who, ts, model, align }: { who: string; ts: string | null; model?: string | null; align?: "end" }) {
  return (
    <div className={cn("flex items-center gap-1.5 text-xs text-muted", align === "end" && "justify-end")}>
      <span>{who}</span>
      {model && <span className="rounded-xs bg-surface-3 px-1.5 text-2xs">{model}</span>}
      <Tooltip content={fullTime(ts)}>
        <span className="flex items-center gap-1 opacity-0 transition-opacity group-hover:opacity-100">
          <Clock size={10} />
          {relTime(ts)}
        </span>
      </Tooltip>
    </div>
  );
}

/**
 * Seção que abre e fecha com ALTURA ANIMADA (`collapseVariants` + `reflow`).
 *
 * Substitui o `<details>` do Leptos: o elemento nativo não dá para animar a abertura (ele troca
 * `display`), e a tarefa pede altura animada no card de ferramenta.
 */
function Disclosure({
  open,
  onToggle,
  summary,
  children,
  tone,
  className,
}: {
  open: boolean;
  onToggle: () => void;
  summary: React.ReactNode;
  children: React.ReactNode;
  tone?: "error";
  className?: string;
}) {
  return (
    <div className={cn("overflow-hidden rounded-lg border bg-surface-2", tone === "error" ? "border-danger-text/40" : "border-line", className)}>
      <motion.button
        type="button"
        onClick={onToggle}
        aria-expanded={open}
        whileTap={tap}
        transition={snappy}
        className="flex w-full min-w-0 cursor-pointer items-center gap-2 px-2.5 py-1.5 text-left transition-colors hover:bg-row-hover"
      >
        <motion.span animate={{ rotate: open ? 90 : 0 }} transition={snappy} className="flex shrink-0 text-muted">
          <ChevronRight size={13} />
        </motion.span>
        {summary}
      </motion.button>
      <AnimatePresence initial={false}>
        {open && (
          <motion.div variants={collapseVariants} initial="initial" animate="animate" exit="exit" transition={reflow} className="overflow-hidden">
            {children}
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}

/* =============================================================================================
   Imagens de uma mensagem
   ============================================================================================= */

/** Cache por (arquivo, uuid): evita reler o `.jsonl` a cada montagem do item. */
const cacheImagens = new Map<string, Promise<ImageData[]>>();

function imagensDoHistorico(path: string, uuid: string): Promise<ImageData[]> {
  const chave = `${path}#${uuid}`;
  let p = cacheImagens.get(chave);
  if (!p) {
    // Falha vira lista vazia: a mensagem cai no selo "N imagem(ns)" em vez de quebrar o item.
    p = chatApi.messageImages(path, uuid).catch(() => [] as ImageData[]);
    cacheImagens.set(chave, p);
  }
  return p;
}

/**
 * Imagens de uma mensagem do usuário, de duas fontes:
 * - **desta sessão**: ficam na loja (`sentImages`), já em base64, porque foi a UI que as leu;
 * - **do histórico**: vêm de `chat_message_images` pelo `uuid` da linha do `.jsonl`, SOB
 *   DEMANDA. O markdown do backend é sanitizado e nunca tem `<img>`, e `Item::User` só traz a
 *   contagem — sem este comando não existiria preview de imagem antiga.
 */
function useMessageImages(entryKey: string, uuid: string, quantas: number): ChatImage[] {
  const enviadas = useChat((s) => s.sentImages[entryKey]);
  const sessionPath = useChat((s) => s.sessionPath);
  const [doDisco, setDoDisco] = useState<ChatImage[]>([]);

  const temEnviadas = !!enviadas?.length;
  useEffect(() => {
    if (temEnviadas || !quantas || !uuid || !sessionPath) return;
    let vivo = true;
    void imagensDoHistorico(sessionPath, uuid).then((lista) => {
      if (!vivo) return;
      setDoDisco(lista.map((im, i) => ({ id: `hist-${uuid}-${i}`, mediaType: im.media_type, data: im.data, name: `imagem-${i + 1}` })));
    });
    return () => {
      vivo = false;
    };
  }, [temEnviadas, quantas, uuid, sessionPath]);

  return useMemo(() => {
    if (enviadas?.length) return enviadas.map((im, i) => ({ id: `env-${entryKey}-${i}`, mediaType: im.media_type, data: im.data, name: im.name }));
    return doDisco;
  }, [enviadas, doDisco, entryKey]);
}

function MessageImages({ entryKey, uuid, quantas }: { entryKey: string; uuid: string; quantas: number }) {
  const imagens = useMessageImages(entryKey, uuid, quantas);
  if (!quantas) return null;
  // Sem os pixels (mensagem antiga que não deu para reler): mostra ao menos quantas eram.
  if (!imagens.length) {
    return (
      <Badge tone="neutral" icon={ImageIcon} className="self-end">
        {quantas} imagem(ns) anexada(s)
      </Badge>
    );
  }
  return (
    <div className="flex flex-wrap justify-end gap-2">
      {imagens.map((_, i) => (
        <Thumb key={imagens[i]!.id} images={imagens} index={i} size={72} />
      ))}
    </div>
  );
}

/* =============================================================================================
   Saída da ferramenta
   ============================================================================================= */

function ToolOutput({ r }: { r: ToolResult }) {
  const longo = r.html.length > CORTE_CHARS || (r.html.match(/\n/g)?.length ?? 0) > CORTE_LINHAS;
  const [aberto, setAberto] = useState(false);
  const cortado = longo && !aberto;
  return (
    <div className="flex flex-col gap-1">
      <div className={cn("text-2xs tracking-wide uppercase", r.is_error ? "text-danger-text" : "text-muted")}>{r.is_error ? "erro" : "resultado"}</div>
      <div className="relative">
        <div className={cn("min-w-0", cortado && "max-h-[210px] overflow-hidden")} dangerouslySetInnerHTML={{ __html: r.html }} />
        {/* Esfumaçado no corte: deixa claro que tem mais texto embaixo. */}
        {cortado && (
          <div
            aria-hidden
            className="pointer-events-none absolute inset-x-0 bottom-0 h-10"
            style={{ background: "linear-gradient(transparent, var(--surface-2))" }}
          />
        )}
      </div>
      {longo && (
        <button type="button" onClick={() => setAberto((v) => !v)} className="press self-start text-xs text-accent-text hover:underline">
          {aberto ? "ver menos" : "ver mais"}
        </button>
      )}
      {r.truncated && <div className="text-xs text-muted">(saída cortada pelo app)</div>}
    </div>
  );
}

/**
 * Botões "abrir transcrição" dos sub-agentes de uma chamada `Task`. Cada um abre uma aba
 * somente leitura — as transcrições podem ter megabytes, então não entram no card.
 */
function SubagentLinks({ lista }: { lista: SubagentInfo[] }) {
  const open = useApp((s) => s.open);
  return (
    <div className="flex flex-wrap gap-1.5">
      {lista.map((s) => {
        const label = subagentLabel(s);
        return (
          <Tooltip
            key={s.agent_id}
            content={`${s.messages} linha(s) · ${(s.size / 1_048_576).toFixed(1).replace(".", ",")} MB · ${s.finished ? "terminou" : "em andamento"}`}
          >
            <Button
              variant="subtle"
              size="xs"
              icon={ExternalLink}
              className="font-mono"
              onClick={() => open({ kind: "subagent", ref: { path: s.path, label } })}
            >
              {label}
            </Button>
          </Tooltip>
        );
      })}
    </div>
  );
}

/* =============================================================================================
   Card de ferramenta
   ============================================================================================= */

function ToolCard({ item }: { item: Extract<Item, { kind: "tool" }> }) {
  const { id, name, summary, input_html, result, ts } = item;
  const busy = useChat((s) => s.busy);
  /**
   * O seletor devolve a LISTA INTEIRA (referência estável da loja) e o filtro vem depois, num
   * `useMemo`. Filtrar dentro do seletor devolveria um array novo a cada chamada, e o
   * `useSyncExternalStore` do React entenderia que o estado mudou em toda renderização:
   * "The result of getSnapshot should be cached" e, logo em seguida, "Maximum update depth
   * exceeded". É a pegadinha clássica do zustand, e esta transcrição caiu nela.
   */
  const subagents = useChat((s) => s.subagents);
  const meus = useMemo(() => subagents.filter((x) => x.tool_use_id === id), [subagents, id]);

  const estado = !result ? "pendente" : result.is_error ? "erro" : "ok";
  const temDiff = input_html.includes('class="diff"');
  /**
   * Diffs, listas de tarefas e cards com sub-agente começam ABERTOS: é o que mais interessa ver,
   * e o link da transcrição do sub-agente ficaria escondido. O plano e as perguntas já aparecem
   * no cartão de decisão, então o card deles começa fechado.
   */
  const [aberto, setAberto] = useState(temDiff || name === "TodoWrite" || meus.length > 0);
  const Icone = toolIcon(name);

  return (
    <Disclosure
      open={aberto}
      onToggle={() => setAberto((v) => !v)}
      tone={estado === "erro" ? "error" : undefined}
      summary={
        <>
          <span className="flex h-5 w-5 shrink-0 items-center justify-center rounded-xs bg-surface-4 text-fg-2">
            <Icone size={12} />
          </span>
          <span className="shrink-0 font-mono text-xs font-semibold text-fg">{toolLabel(name)}</span>
          <span className="ellipsis min-w-0 flex-1 font-mono text-xs text-muted" title={summary}>
            {summary}
          </span>
          <Tooltip content={fullTime(ts)}>
            <span className="flex w-4 shrink-0 justify-center">
              {estado === "ok" ? (
                <CircleCheck size={13} className="text-ok-text" />
              ) : estado === "erro" ? (
                <CircleX size={13} className="text-danger-text" />
              ) : busy ? (
                <Loader2 size={13} className="animate-spin text-acc-text" />
              ) : (
                <Clock size={12} className="text-muted" />
              )}
            </span>
          </Tooltip>
        </>
      }
    >
      <div className="flex flex-col gap-1.5 px-2.5 pt-0.5 pb-2">
        {/* HTML do backend: comando realçado, diff da edição, lista de tarefas. Já sanitizado. */}
        {input_html && <div className="tool-html min-w-0" dangerouslySetInnerHTML={{ __html: input_html }} />}
        {meus.length > 0 && <SubagentLinks lista={meus} />}
        {result && <ToolOutput r={result} />}
        {!result && !input_html && <div className="text-xs text-muted">preparando…</div>}
      </div>
    </Disclosure>
  );
}

/* =============================================================================================
   Um item
   ============================================================================================= */

/**
 * Um item da transcrição.
 *
 * `memo` é o que torna a lista barata: o `onEvent` da loja troca a identidade de UM item por
 * vez (o `upsert` preserva os outros objetos), então só esse re-renderiza — mesmo com um
 * `text_delta` chegando por token.
 */
export const ItemView = memo(function ItemView({ item, entryKey, readOnly }: { item: Item; entryKey: string; readOnly?: boolean }) {
  switch (item.kind) {
    case "user":
      return (
        <div className="group flex flex-col items-end gap-1">
          <Meta who="Você" ts={item.ts} align="end" />
          {/* Bolha tingida com o acento da CONTA (`--acc`), sem vidro: é item de lista rolável. */}
          <div
            className="prose max-w-[85%] min-w-0 rounded-lg rounded-br-xs border border-acc-line bg-acc-soft px-3.5 py-2"
            dangerouslySetInnerHTML={{ __html: item.html }}
          />
          {!readOnly && <MessageImages entryKey={entryKey} uuid={item.uuid} quantas={item.images} />}
          {readOnly && item.images > 0 && (
            <Badge tone="neutral" icon={ImageIcon}>
              {item.images} imagem(ns)
            </Badge>
          )}
        </div>
      );

    case "assistant":
      return (
        <div className="group flex flex-col gap-1">
          <Meta who="Claude" ts={item.ts} model={item.model} />
          <div className="prose min-w-0" dangerouslySetInnerHTML={{ __html: item.html }} />
        </div>
      );

    case "thinking":
      return <ThinkingItem item={item} />;

    case "tool":
      return <ToolCard item={item} />;

    case "system":
      return <SystemItem item={item} />;
  }
});

function ThinkingItem({ item }: { item: Extract<Item, { kind: "thinking" }> }) {
  const [aberto, setAberto] = useState(false);
  const Icone = thinkingIcon;
  return (
    <Disclosure
      open={aberto}
      onToggle={() => setAberto((v) => !v)}
      summary={
        <>
          <Icone size={13} className="shrink-0 text-muted" />
          <span className="text-xs text-muted italic">Pensamento</span>
          <span className="flex-1" />
          <Tooltip content={fullTime(item.ts)}>
            <span className="shrink-0 text-xs text-muted">{relTime(item.ts)}</span>
          </Tooltip>
        </>
      }
    >
      <div className="prose px-3.5 pt-1 pb-2.5 text-sm text-fg-2" dangerouslySetInnerHTML={{ __html: item.html }} />
    </Disclosure>
  );
}

function SystemItem({ item }: { item: Extract<Item, { kind: "system" }> }) {
  const { level, html, ts } = item;
  const [aberto, setAberto] = useState(false);

  // Resumo de compactação longo: colapsado, porque ocupa a tela inteira.
  if (level === "compact" && html.length > 300) {
    return (
      <Disclosure
        open={aberto}
        onToggle={() => setAberto((v) => !v)}
        summary={<span className="text-xs text-muted">Conversa compactada (resumo)</span>}
      >
        <div className="prose px-3.5 pt-1 pb-2.5 text-sm text-fg-2" dangerouslySetInnerHTML={{ __html: html }} />
      </Disclosure>
    );
  }

  // Marco de compactação: uma régua atravessando a conversa.
  if (level === "compact") {
    return (
      <div className="flex items-center gap-2.5 py-1 text-xs text-muted">
        <span className="h-px flex-1 bg-line-strong" />
        <span dangerouslySetInnerHTML={{ __html: html }} />
        <span className="h-px flex-1 bg-line-strong" />
      </div>
    );
  }

  const tons: Record<string, string> = {
    command: "bg-surface-3 text-fg-2 font-mono",
    warning: "bg-warn-soft text-warn-text",
    error: "bg-danger-soft text-danger-text",
    notice: "bg-warn-soft text-warn-text",
    info: "text-muted",
  };
  /**
   * O alinhamento vai no INVÓLUCRO, não na caixa.
   *
   * O `self-center` estava direto na caixa, mas quem é filho do flex da transcrição é o
   * `motion.div` que a `TranscriptList` põe em volta — então o `align-self` não valia para
   * nada e um aviso de uma linha atravessava a conversa inteira.
   */
  return (
    <div className={cn("flex min-w-0", level === "error" ? "justify-start" : "justify-center")}>
      <div className={cn("max-w-full min-w-0 rounded-md px-2.5 py-1 text-sm", tons[level] ?? "text-muted")} title={fullTime(ts)}>
        <div className="flex items-start gap-1.5">
          {(level === "warning" || level === "notice") && <TriangleAlert size={13} className="mt-0.5 shrink-0" />}
          {level === "error" && <CircleX size={13} className="mt-0.5 shrink-0" />}
          <div className="prose min-w-0" dangerouslySetInnerHTML={{ __html: html }} />
        </div>
      </div>
    </div>
  );
}
