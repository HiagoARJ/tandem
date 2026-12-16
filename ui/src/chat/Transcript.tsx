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
import { Bot, Check, ChevronRight, CircleCheck, CircleX, Clock, Copy, ExternalLink, Image as ImageIcon, Loader2, MessageSquare, TriangleAlert } from "lucide-react";
import { memo, useEffect, useMemo, useRef, useState } from "react";
import { toast } from "sonner";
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
import { tipoDaEntrada } from "../agents/useAgentsMap";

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
  acoes,
  children,
  tone,
  className,
}: {
  open: boolean;
  onToggle: () => void;
  summary: React.ReactNode;
  /**
   * Botões que moram NA LINHA do resumo mas FORA do botão que abre e fecha (botão dentro de
   * botão é HTML inválido, e o clique abriria o cartão junto). Ex.: "Transcrição" no `Agent`.
   */
  acoes?: React.ReactNode;
  children: React.ReactNode;
  tone?: "error";
  className?: string;
}) {
  return (
    <div className={cn("ui-card overflow-hidden rounded-lg border bg-surface-2", tone === "error" ? "border-danger-text/40" : "border-line", className)}>
      <div className="flex min-w-0 items-center">
        <motion.button
          type="button"
          onClick={onToggle}
          aria-expanded={open}
          whileTap={tap}
          transition={snappy}
          className="flex min-h-8 w-full min-w-0 flex-1 cursor-pointer items-center gap-2 px-2.5 py-1.5 text-left transition-colors hover:bg-row-hover"
        >
          <motion.span animate={{ rotate: open ? 90 : 0 }} transition={snappy} className="flex shrink-0 text-muted">
            <ChevronRight size={13} />
          </motion.span>
          {summary}
        </motion.button>
        {acoes && <div className="flex shrink-0 items-center gap-1.5 pr-2 pl-1">{acoes}</div>}
      </div>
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

/** Cache por (arquivo, origem): evita reler o `.jsonl` a cada montagem do item. */
const cacheImagens = new Map<string, Promise<ImageData[]>>();

/** `uuid` = anexo de uma mensagem; `tool_use_id` = imagem dentro do resultado da ferramenta. */
type Origem = { uuid: string; toolUseId?: undefined } | { toolUseId: string; uuid?: undefined };

function imagensDoHistorico(path: string, origem: Origem): Promise<ImageData[]> {
  const chave = `${path}#${origem.uuid ?? ""}#${origem.toolUseId ?? ""}`;
  let p = cacheImagens.get(chave);
  if (!p) {
    // Falha vira lista vazia: a mensagem cai no selo "N imagem(ns)" em vez de quebrar o item.
    p = chatApi.messageImages({ path, uuid: origem.uuid, tool_use_id: origem.toolUseId }).catch(() => [] as ImageData[]);
    cacheImagens.set(chave, p);
  }
  return p;
}

/**
 * Imagens de uma mensagem ou de um resultado de ferramenta, de duas fontes:
 * - **desta sessão**: ficam na loja (`sentImages`), já em base64, porque foi a UI que as leu;
 * - **do histórico**: vêm de `chat_message_images` SOB DEMANDA. O markdown do backend é
 *   sanitizado e nunca tem `<img>`, e a transcrição só traz a contagem — sem esse comando não
 *   existiria preview de imagem antiga.
 *
 * O backend cobre as três formas que o CLI grava: bloco `image` no topo da mensagem, anotação
 * `[Image: source: …]` apontando para um arquivo no disco, e imagem aninhada no `tool_result`
 * (um `Read` de `.png`). Aqui a diferença é só qual chave vai no pedido.
 */
function useMessageImages(entryKey: string, origem: Origem, quantas: number): ChatImage[] {
  const enviadas = useChat((s) => s.sentImages[entryKey]);
  const sessionPath = useChat((s) => s.sessionPath);
  const [doDisco, setDoDisco] = useState<ChatImage[]>([]);
  const id = origem.uuid ?? origem.toolUseId ?? "";

  const temEnviadas = !!enviadas?.length;
  useEffect(() => {
    if (temEnviadas || !quantas || !id || !sessionPath) return;
    let vivo = true;
    void imagensDoHistorico(sessionPath, origem).then((lista) => {
      if (!vivo) return;
      setDoDisco(lista.map((im, i) => ({ id: `hist-${id}-${i}`, mediaType: im.media_type, data: im.data, name: `imagem-${i + 1}` })));
    });
    return () => {
      vivo = false;
    };
    // `origem` é recriado a cada render; quem identifica o pedido é `id`.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [temEnviadas, quantas, id, sessionPath]);

  return useMemo(() => {
    if (enviadas?.length) return enviadas.map((im, i) => ({ id: `env-${entryKey}-${i}`, mediaType: im.media_type, data: im.data, name: im.name }));
    return doDisco;
  }, [enviadas, doDisco, entryKey]);
}

function MessageImages({
  entryKey,
  origem,
  quantas,
  alinharAEsquerda,
}: {
  entryKey: string;
  origem: Origem;
  quantas: number;
  /** Mensagem do usuário alinha à direita; cartão de ferramenta, à esquerda. */
  alinharAEsquerda?: boolean;
}) {
  const imagens = useMessageImages(entryKey, origem, quantas);
  if (!quantas) return null;
  // Sem os pixels (mensagem antiga que não deu para reler): mostra ao menos quantas eram.
  if (!imagens.length) {
    return (
      <Badge tone="neutral" icon={ImageIcon} className={alinharAEsquerda ? "self-start" : "self-end"}>
        {quantas} imagem(ns) anexada(s)
      </Badge>
    );
  }
  return (
    <div className={cn("flex flex-wrap gap-2", alinharAEsquerda ? "justify-start" : "justify-end")}>
      {imagens.map((_, i) => (
        <Thumb key={imagens[i]!.id} images={imagens} index={i} size={72} />
      ))}
    </div>
  );
}

/* =============================================================================================
   Copiar
   ============================================================================================= */

/**
 * Texto puro de um HTML do backend, como o usuário espera colar: o conteúdo dos blocos de código
 * (sem a faixa da linguagem, que é `::before` e não entra no texto) e, num diff, sem a coluna de
 * números de linha.
 */
function textoDoHtml(html: string): string {
  const doc = new DOMParser().parseFromString(html, "text/html");
  doc.querySelectorAll("td.ln").forEach((e) => e.remove());
  const blocos = [...doc.querySelectorAll("pre")];
  const texto = blocos.length ? blocos.map((b) => b.textContent ?? "").join("\n\n") : (doc.body.textContent ?? "");
  return texto.replace(/\s+$/, "");
}

/** Botão "copiar" que vira "copiado" por um instante. `texto` só é montado no clique. */
function Copiar({ texto, rotulo, className }: { texto: () => string; rotulo: string; className?: string }) {
  const [ok, setOk] = useState(false);
  return (
    <button
      type="button"
      aria-label={rotulo}
      title={rotulo}
      onClick={(e) => {
        e.stopPropagation();
        const t = texto();
        const feito = () => {
          setOk(true);
          window.setTimeout(() => setOk(false), 1400);
        };
        // A API de área de transferência recusa com a janela sem foco; o `execCommand` antigo
        // ainda copia nesse caso.
        navigator.clipboard.writeText(t).then(feito, () => {
          const area = document.createElement("textarea");
          area.value = t;
          area.style.cssText = "position:fixed;opacity:0";
          document.body.appendChild(area);
          area.select();
          const copiou = document.execCommand("copy");
          area.remove();
          if (copiou) feito();
          else toast.error("Não deu para copiar");
        });
      }}
      className={cn(
        "flex h-[18px] cursor-pointer items-center gap-1 rounded-xs px-1.5 text-2xs tracking-wide uppercase transition-colors hover:bg-row-hover hover:text-fg",
        ok ? "text-ok-text" : "text-muted",
        className,
      )}
    >
      {ok ? <Check size={11} aria-hidden /> : <Copy size={11} aria-hidden />}
      {ok ? "copiado" : "copiar"}
    </button>
  );
}

/* =============================================================================================
   Saída da ferramenta
   ============================================================================================= */

function ToolOutput({ r, toolUseId, readOnly }: { r: ToolResult; toolUseId: string; readOnly?: boolean }) {
  /**
   * Relatório de sub-agente: o backend tirou a moldura em inglês do harness e renderizou o
   * markdown (`transcript.rs`, `tool_result_html`). Quem passa a dizer "isto é saída de modelo,
   * não é você falando" é o RÓTULO aqui — a moldura existia para isso, e essa informação não pode
   * sumir junto com ela.
   */
  const relatorio = r.html.includes('class="prose subagent-report"');
  const longo = r.html.length > CORTE_CHARS || (r.html.match(/\n/g)?.length ?? 0) > CORTE_LINHAS;
  const [aberto, setAberto] = useState(false);
  const cortado = longo && !aberto;
  // Resultado só de IMAGEM (um `Read` de `.png`) não tem texto nenhum: sem rótulo e sem caixa
  // vazia embaixo da miniatura.
  const temTexto = r.html.trim().length > 0;
  return (
    <div className="flex flex-col gap-1">
      {temTexto &&
        (relatorio ? (
          <div className="flex min-w-0 flex-wrap items-center gap-x-1.5 text-xs">
            <Bot size={12} className={cn("shrink-0", r.is_error ? "text-danger-text" : "text-acc-text")} aria-hidden />
            <span className={cn("font-semibold", r.is_error ? "text-danger-text" : "text-fg-2")}>Relatório do sub-agente</span>
            <span className="text-muted">· saída de modelo, não é mensagem sua</span>
          </div>
        ) : (
          <div className="flex items-center justify-between gap-2">
            <div className={cn("text-2xs tracking-wide uppercase", r.is_error ? "text-danger-text" : "text-muted")}>{r.is_error ? "erro" : "resultado"}</div>
            {/* Copia a saída INTEIRA, mesmo cortada no "ver mais". */}
            <Copiar texto={() => textoDoHtml(r.html)} rotulo={r.is_error ? "Copiar o erro" : "Copiar o resultado"} />
          </div>
        ))}
      {temTexto && (
        <div className="relative">
          <div className={cn("min-w-0", cortado && (relatorio ? "max-h-[320px] overflow-hidden" : "max-h-[210px] overflow-hidden"))} dangerouslySetInnerHTML={{ __html: r.html }} />
          {/* Esfumaçado no corte: deixa claro que tem mais texto embaixo. */}
          {cortado && (
            <div
              aria-hidden
              className="pointer-events-none absolute inset-x-0 bottom-0 h-10"
              style={{ background: "linear-gradient(transparent, var(--surface-2))" }}
            />
          )}
        </div>
      )}
      {longo && temTexto && (
        <button type="button" onClick={() => setAberto((v) => !v)} aria-expanded={aberto} className="press min-h-6 self-start text-xs text-accent-text hover:underline">
          {aberto ? "ver menos" : "ver mais"}
        </button>
      )}
      {/* Um `Read` de imagem devolve os pixels DENTRO do resultado: vira miniatura, como num
          anexo de mensagem. Na aba somente leitura fica só o selo (ela não conhece o `.jsonl`
          da conversa principal, que é de onde a imagem seria lida). */}
      {r.images > 0 &&
        (readOnly ? (
          <Badge tone="neutral" icon={ImageIcon}>
            {r.images} imagem(ns)
          </Badge>
        ) : (
          <MessageImages entryKey={`tool-${toolUseId}`} origem={{ toolUseId }} quantas={r.images} alinharAEsquerda />
        ))}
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
   Sub-agente trabalhando (cartão `Task` durante a execução)
   ============================================================================================= */

/**
 * O que o sub-agente está fazendo agora, dentro do cartão `Task`.
 *
 * Assina SÓ a fatia deste `tool_use_id`: `subagentLive[id]` mantém a identidade quando outro
 * sub-agente recebe um passo, então dois `Task` em paralelo não re-renderizam um ao outro — e
 * nenhum deles re-renderiza a transcrição. A cauda é limitada na loja (`SUBAGENT_TAIL`); o
 * registro completo fica no disco e abre na aba somente leitura quando termina.
 */
function SubagentLive({ id }: { id: string }) {
  const vivo = useChat((s) => s.subagentLive[id]);
  if (!vivo) return null;
  return (
    <motion.div
      variants={collapseVariants}
      initial="initial"
      animate="animate"
      className="flex min-w-0 flex-col gap-1 overflow-hidden rounded-md border border-acc-line bg-acc-softer px-2.5 py-2"
    >
      <div className="flex items-center gap-2 text-xs">
        <Loader2 size={12} className="shrink-0 animate-spin text-acc-text" />
        <span className="font-semibold text-fg">{vivo.running ? `Rodando ${vivo.running}…` : "Trabalhando…"}</span>
        <span className="flex-1" />
        {vivo.failed && (
          <Badge tone="danger" icon={CircleX}>
            erro
          </Badge>
        )}
        <span className="tabular text-muted">{vivo.count} passo(s)</span>
      </div>
      {/* `AnimatePresence` não entra aqui de propósito: a cauda muda a cada passo e animar a
          saída de uma lista que rola sozinha só produziria tremedeira. */}
      <ol className="flex min-w-0 flex-col gap-0.5">
        {vivo.steps.map((p, i) => {
          const Icone = p.kind === "tool" ? toolIcon(p.name ?? "") : p.kind === "tool_result" ? (p.is_error ? CircleX : CircleCheck) : MessageSquare;
          return (
            <li key={`${i}-${p.text.slice(0, 12)}`} className="flex min-w-0 items-baseline gap-1.5 text-xs">
              <Icone size={11} className={cn("shrink-0 translate-y-0.5", p.is_error ? "text-danger-text" : "text-muted")} />
              {p.name && <span className="shrink-0 font-mono text-fg-2">{toolLabel(p.name)}</span>}
              <span className="ellipsis min-w-0 flex-1 text-muted" title={p.text}>
                {p.text}
              </span>
            </li>
          );
        })}
      </ol>
    </motion.div>
  );
}

/** Selo compacto no resumo do cartão: contador + pulso, visível com o cartão fechado. */
function SubagenteEmAndamento({ id }: { id: string }) {
  const vivo = useChat((s) => s.subagentLive[id]);
  if (!vivo) return null;
  return (
    <Tooltip content={vivo.running ? `Sub-agente rodando ${vivo.running}` : "Sub-agente trabalhando"}>
      <Badge tone={vivo.failed ? "warn" : "acc"}>
        <span className="pulse-dot inline-block h-1.5 w-1.5 rounded-full bg-current" />
        <span className="tabular">{vivo.count}</span>
      </Badge>
    </Tooltip>
  );
}

/* =============================================================================================
   Card de ferramenta
   ============================================================================================= */

/** Ferramentas cujo resumo é um CAMINHO de arquivo: o nome vem primeiro (ver `ResumoArquivo`). */
const DE_ARQUIVO = new Set(["Read", "Edit", "Write", "MultiEdit", "NotebookEdit"]);

/**
 * Resumo de ferramenta de arquivo com o NOME primeiro e a pasta depois, apagada.
 *
 * Antes era o caminho inteiro numa linha com reticências no fim: a 900 px cabiam ~61 de 132
 * caracteres e o que sumia era justamente o nome do arquivo (auditoria, P1). Agora o que corta é a
 * pasta; o caminho completo continua no `title`.
 */
function ResumoArquivo({ caminho }: { caminho: string }) {
  const corte = Math.max(caminho.lastIndexOf("/"), caminho.lastIndexOf("\\"));
  const nome = corte >= 0 ? caminho.slice(corte + 1) : caminho;
  const pasta = corte >= 0 ? caminho.slice(0, corte) : "";
  return (
    <span className="flex min-w-0 flex-1 items-baseline gap-1.5 font-mono text-xs" title={caminho}>
      <span className="ellipsis max-w-full shrink-0 text-fg-2">{nome}</span>
      {pasta && <span className="ellipsis min-w-0 flex-1 text-muted">{pasta}</span>}
    </span>
  );
}

function ToolCard({ item, readOnly }: { item: Extract<Item, { kind: "tool" }>; readOnly?: boolean }) {
  const { id, name, summary, input_html, result, ts } = item;
  const busy = useChat((s) => s.busy);
  const open = useApp((s) => s.open);
  /**
   * O seletor devolve a LISTA INTEIRA (referência estável da loja) e o filtro vem depois, num
   * `useMemo`. Filtrar dentro do seletor devolveria um array novo a cada chamada, e o
   * `useSyncExternalStore` do React entenderia que o estado mudou em toda renderização:
   * "The result of getSnapshot should be cached" e, logo em seguida, "Maximum update depth
   * exceeded". É a pegadinha clássica do zustand, e esta transcrição caiu nela.
   */
  const subagents = useChat((s) => s.subagents);
  const meus = useMemo(() => subagents.filter((x) => x.tool_use_id === id), [subagents, id]);
  /** Só um booleano: o detalhe fica dentro de `<SubagentLive>`, que re-renderiza sozinho. */
  const temSubagenteVivo = useChat((s) => !!s.subagentLive[id]);

  const estado = !result ? "pendente" : result.is_error ? "erro" : "ok";
  /**
   * ENTRADA SOB DEMANDA. O resumo humano vem primeiro; a entrada crua só quando pedida:
   * - `Agent`/`Task`: o prompt (já em markdown, montado em `transcript.rs`) fica atrás de
   *   "ver prompt" — é longo, e quem lê a conversa quer o resultado, não a encomenda;
   * - ferramentas sem apresentação própria (`Read`, `Grep`, `Glob`, `WebFetch`, `Skill`, MCP…)
   *   caem no JSON cru, que repete o resumo com chaves e aspas: fica atrás de "ver entrada".
   * Se o resumo está vazio, o JSON é a única pista do que a ferramenta recebeu, e aparece direto.
   */
  const agente = input_html.includes('class="agent-call"');
  const tipoAgente = agente ? tipoDaEntrada(input_html) : "";
  const jsonCru = input_html.includes('data-lang="json"');
  const entradaSobDemanda = agente || (jsonCru && summary.trim() !== "");
  const [verEntrada, setVerEntrada] = useState(false);
  /**
   * Todo cartão começa ABERTO, a pedido do usuário: ele quer ver o que o Claude fez (comando,
   * diff, saída) sem clicar em cada um. O que continua sob demanda é só a entrada crua acima
   * (`verEntrada`): o prompt de um sub-agente e o JSON que repete o resumo.
   */
  const [aberto, setAberto] = useState(true);
  const Icone = toolIcon(name);
  const unico = meus.length === 1 ? meus[0]! : null;

  /** Fora do botão do resumo (ver `Disclosure.acoes`). `secondary`, nunca `ghost`, em ação de cartão. */
  let acoes: React.ReactNode = null;
  if (unico) {
    const label = subagentLabel(unico);
    acoes = (
      <Tooltip content={`${label}\n${unico.messages} linha(s) · ${(unico.size / 1_048_576).toFixed(1).replace(".", ",")} MB · ${unico.finished ? "terminou" : "em andamento"}`}>
        <Button variant="secondary" size="xs" icon={ExternalLink} aria-label={`Abrir a transcrição de ${label}`} onClick={() => open({ kind: "subagent", ref: { path: unico.path, label } })}>
          Transcrição
        </Button>
      </Tooltip>
    );
  } else if (meus.length > 1) {
    acoes = <Badge tone="neutral">{meus.length} transcrições</Badge>;
  }

  return (
    <Disclosure
      open={aberto}
      onToggle={() => setAberto((v) => !v)}
      tone={estado === "erro" ? "error" : undefined}
      acoes={acoes}
      summary={
        <>
          <span className="flex h-5 w-5 shrink-0 items-center justify-center rounded-xs bg-surface-4 text-fg-2">
            <Icone size={12} />
          </span>
          <span className="shrink-0 font-mono text-xs font-semibold text-fg">{toolLabel(name)}</span>
          {tipoAgente && <Badge tone="acc">{tipoAgente}</Badge>}
          {DE_ARQUIVO.has(name) && summary ? (
            <ResumoArquivo caminho={summary} />
          ) : (
            <span className={cn("ellipsis min-w-0 flex-1 text-xs", agente ? "text-fg-2" : "font-mono text-muted")} title={summary}>
              {summary}
            </span>
          )}
          {/* Legível de relance com o cartão fechado: dá para ver que o sub-agente está vivo. */}
          {temSubagenteVivo && !result && <SubagenteEmAndamento id={id} />}
          <Tooltip content={fullTime(ts)}>
            <span className="flex w-4 shrink-0 justify-center">
              {estado === "ok" ? (
                <CircleCheck size={13} className="text-ok-text" aria-label="concluída" />
              ) : estado === "erro" ? (
                <CircleX size={13} className="text-danger-text" aria-label="erro" />
              ) : busy ? (
                <Loader2 size={13} className="animate-spin text-acc-text" aria-label="rodando" />
              ) : (
                <Clock size={12} className="text-muted" aria-label="sem resultado" />
              )}
            </span>
          </Tooltip>
        </>
      }
    >
      <div className="flex flex-col gap-1.5 px-2.5 pt-0.5 pb-2">
        {/* HTML do backend: comando realçado, diff da edição, lista de tarefas. Já sanitizado. */}
        {input_html &&
          (entradaSobDemanda ? (
            <>
              <button
                type="button"
                onClick={() => setVerEntrada((v) => !v)}
                aria-expanded={verEntrada}
                className="press flex min-h-6 items-center gap-1 self-start text-xs text-accent-text hover:underline"
              >
                <ChevronRight size={12} className={cn("transition-transform", verEntrada && "rotate-90")} aria-hidden />
                {agente ? (verEntrada ? "esconder o prompt" : "ver prompt") : verEntrada ? "esconder a entrada" : "ver entrada"}
              </button>
              {verEntrada && <div className="tool-html min-w-0" dangerouslySetInnerHTML={{ __html: input_html }} />}
            </>
          ) : (
            <div className="relative min-w-0">
              <div className="tool-html min-w-0" dangerouslySetInnerHTML={{ __html: input_html }} />
              {/* Comando (Bash, PowerShell...): copiar fica na faixa da linguagem, à direita. A
                  faixa é `sticky`, então o botão fica por cima dela no mesmo lugar. */}
              {input_html.includes('<pre class="code"') && (
                <Copiar texto={() => textoDoHtml(input_html)} rotulo="Copiar o comando" className="absolute top-[8px] right-2 z-[2] bg-surface-2" />
              )}
            </div>
          ))}
        {temSubagenteVivo && !result && <SubagentLive id={id} />}
        {meus.length > 1 && <SubagentLinks lista={meus} />}
        {result && <ToolOutput r={result} toolUseId={id} readOnly={readOnly} />}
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
        // `data-user-msg`: âncora para a faixa "sua última mensagem" do topo saber se esta
        // bolha está à vista e rolar até ela.
        <div data-user-msg={entryKey} className="group flex flex-col items-end gap-1">
          <Meta who="Você" ts={item.ts} align="end" />
          {/* Bolha tingida com o acento da CONTA (`--acc`), sem vidro: é item de lista rolável. */}
          <div
            className="prose max-w-[85%] min-w-0 rounded-lg rounded-br-xs border border-acc-line bg-acc-soft px-3.5 py-2"
            dangerouslySetInnerHTML={{ __html: item.html }}
          />
          {!readOnly && <MessageImages entryKey={entryKey} origem={{ uuid: item.uuid }} quantas={item.images} />}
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
      return <ToolCard item={item} readOnly={readOnly} />;

    case "system":
      return <SystemItem item={item} />;
  }
});

function ThinkingItem({ item }: { item: Extract<Item, { kind: "thinking" }> }) {
  // Aberto de saída, como os cartões de ferramenta: o raciocínio é para ser lido, não clicado.
  const [aberto, setAberto] = useState(true);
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
