/**
 * Chat ao vivo de uma aba. Porte de `ChatView` em `ui-leptos/src/chat/mod.rs`.
 *
 * - um processo `claude.exe` por aba (no backend, `commands/chat.rs`);
 * - a aba fica MONTADA quando inativa (o `App` só a esconde), então o processo, o streaming e a
 *   posição da rolagem continuam vivos em segundo plano. Fechar a aba encerra o processo;
 * - conversa existente: o histórico vem de `chat_history` (com os diffs) e o processo só sobe no
 *   primeiro envio, com `--resume <id>`. Conversa nova: quando ganha id e `.jsonl`, a aba passa
 *   a apontar para ela (`retitle`) e o título muda.
 *
 * ===== ROLAGEM (o bug que o usuário acabou de reportar na tela de Contas) =====
 * Esta visão NÃO usa `<Page>`: ela tem três faixas (cabeçalho fixo, miolo que rola, composer
 * fixo), e o `<Page>` é uma coluna única rolável. Então o contrato dele é cumprido à mão:
 * `layer` (a camada de contraste sobre o Mica) + `min-h-0` em **todo** flex do caminho
 * (raiz → miolo). Sem o `min-h-0`, `min-height` de um filho de flex vale `auto`, o miolo cresce
 * além da janela e o `overflow-y-auto` nunca rola — é exatamente o bug de Contas.
 *
 * ===== RE-RENDER DURANTE O STREAMING =====
 * O `ChatView` assina só o que muda devagar (título, modo, estado do processo). Tudo que muda a
 * cada token vive em componente próprio e minúsculo — [`Lista`], [`BlocoAoVivo`],
 * [`AutoScroll`] — cada um assinando uma fatia da loja. Assim um `text_delta` não re-cria os
 * 200 elementos da transcrição 60 vezes por segundo.
 */

import { AnimatePresence, motion } from "motion/react";
import { ArrowRightLeft, Bot, Check, ChevronDown, Folder, Hash, MessageSquare, Network, RefreshCw, RotateCcw, TriangleAlert, X } from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import { cn } from "../lib/cn";
import { api, listen, events } from "../lib/tauri";
import { hasLogin, touches, type SessionRef, type SessionsChanged } from "../lib/types";
import { pop, rowVariants, slide, viewVariants } from "../lib/motion";
import { fail, useApp } from "../stores/app";
import { Badge, Dot } from "../components/Badge";
import { Button, IconButton } from "../components/Button";
import { Menu, type MenuEntry } from "../components/Menu";
import { EmptyState } from "../components/Glass";
import { Segmented } from "../components/controls";
import { Tooltip } from "../components/Tooltip";
import { Composer, focusComposer } from "./Composer";
import { ContextFolders } from "./ContextFolders";
import { ChatCtx, useChat, useChatStore } from "./context";
import { registrarLoja } from "./registry";
import { AgentMap } from "../agents/AgentMap";
import { thinkingIcon } from "./icons";
import { ImageViewerProvider } from "./ImageViewer";
import { PermissionPanel } from "./Permission";
import { createChat, type ChatStore } from "./store";
import { ItemView, TranscriptList } from "./Transcript";
import { esc, fmtTokens, modeLabel, type LiveBlock } from "./types";
import "./chat.css";

/** Distância do fim (px) em que ainda consideramos que o usuário está "colado" embaixo. */
const PERTO_DO_FIM = 60;

/* =============================================================================================
   Raiz
   ============================================================================================= */

export interface ChatViewProps {
  tab: number;
  account: string;
  project: string;
  session: SessionRef | null;
}

export function ChatView({ tab, account, project, session }: ChatViewProps) {
  // Uma loja por montagem da aba. `useState` com inicializador: criar na renderização direto
  // geraria uma loja nova (e um `tab_id` novo no backend) a cada render.
  const [store] = useState<ChatStore>(() => createChat({ tab, account, project, session }));
  // O Mapa de agentes em ABA SEPARADA não vê este contexto; ele acha a loja por aqui.
  useEffect(() => registrarLoja(tab, store), [tab, store]);
  return (
    <ChatCtx.Provider value={store}>
      {/* O visualizador de imagem é por ABA: o `layoutId` da miniatura precisa do mesmo
          `LayoutGroup`, e duas abas nunca mostram a mesma imagem ao mesmo tempo. */}
      <ImageViewerProvider>
        <Corpo tab={tab} account={account} project={project} />
      </ImageViewerProvider>
    </ChatCtx.Provider>
  );
}

/* =============================================================================================
   Corpo
   ============================================================================================= */

function Corpo({ tab, account, project }: { tab: number; account: string; project: string }) {
  // `useChatStore` NÃO assina nada: dá a loja, e as ações/valores saem de `getState()` na hora
  // de usar. Assinar o estado inteiro aqui re-renderizaria a visão a cada token do streaming,
  // que é exatamente o que os componentes pequenos abaixo existem para evitar.
  const store = useChatStore();

  const raiz = useRef<HTMLDivElement>(null);
  const miolo = useRef<HTMLDivElement>(null);
  /** Em ref, e não em estado: muda a cada evento de rolagem e não deve re-renderizar nada. */
  const colado = useRef(true);
  const [mostrarIrAoFim, setMostrarIrAoFim] = useState(false);
  /**
   * As duas "abas" da conversa. As duas ficam MONTADAS e só a inativa é escondida: trocar para o
   * mapa e voltar não pode perder a posição da rolagem nem o "colado no fim" da transcrição.
   */
  const [vista, setVista] = useState<"conversa" | "agentes">("conversa");

  const ativa = useApp((s) => s.active === tab);
  const sessionPath = useChat((s) => s.sessionPath);
  const cor = useApp((s) => s.colorOf(account));
  const nomeConta = useApp((s) => s.account(account)?.name ?? account);
  const nomeProjeto = useMemo(() => project.split(/[\\/]/).filter(Boolean).pop() ?? project, [project]);

  const rolarAoFim = useCallback(() => {
    requestAnimationFrame(() => {
      const el = miolo.current;
      if (el) el.scrollTop = el.scrollHeight;
    });
  }, []);

  const aoRolar = useCallback(() => {
    const el = miolo.current;
    if (!el) return;
    const perto = el.scrollHeight - el.scrollTop - el.clientHeight < PERTO_DO_FIM;
    if (perto !== colado.current) {
      colado.current = perto;
      setMostrarIrAoFim(!perto);
    }
  }, []);

  /** Chamado pelo [`AutoScroll`] a cada mudança que pode ter crescido a lista. */
  const seguirFim = useCallback(() => {
    if (colado.current) rolarAoFim();
  }, [rolarAoFim]);

  // Liga os eventos do backend e, na saída, fecha o processo da aba.
  useEffect(() => store.getState().attach(), [store]);

  // Primeira carga do histórico (depois disto, os itens chegam ao vivo).
  useEffect(() => {
    store.getState().loadHistory();
  }, [store]);

  /**
   * A conversa mudou no disco (ex.: o usuário continuou no terminal) e esta aba não tem
   * processo: recarrega. `loadHistory` já desiste sozinho se houver processo ou turno em curso.
   * O caminho sai de `getState()` DENTRO do callback: o ouvinte vive mais que este render, e uma
   * conversa nova só ganha `.jsonl` depois da primeira resposta.
   */
  useEffect(() => {
    const p = listen<SessionsChanged>(events.SESSIONS_CHANGED, (e) => {
      const st = store.getState();
      if (st.sessionPath && touches(e, account, st.sessionPath)) st.loadHistory();
    });
    return () => void p.then((un) => un()).catch(() => undefined);
  }, [store, account]);

  // Ao voltar para a aba: rola para o fim (se estava lá) e foca o composer.
  useEffect(() => {
    if (!ativa) return;
    if (colado.current) rolarAoFim();
    const id = requestAnimationFrame(() => focusComposer(raiz.current));
    return () => cancelAnimationFrame(id);
  }, [ativa, rolarAoFim]);

  return (
    <div
      ref={raiz}
      // Âncora para quem precisa achar o composer DESTA aba (foco do cartão de decisão).
      data-chat-raiz={tab}
      // `--acc` = cor da conta. Tudo abaixo herda (bolha, bordas, brilhos, cursor do streaming).
      style={{ "--acc": cor } as CSSProperties}
      className="layer flex h-full min-h-0 flex-col"
    >
      <Cabecalho nomeConta={nomeConta} cor={cor} project={project} nomeProjeto={nomeProjeto} vista={vista} onVista={setVista} />
      <Avisos />

      <div className="relative flex min-h-0 flex-1 flex-col">
        {/* Mapa de agentes: a segunda "aba" da conversa, com o estado AO VIVO desta loja. */}
        <div className={cn("min-h-0 flex-1 overflow-x-hidden overflow-y-auto px-6 py-5", vista !== "agentes" && "hidden")}>
          {vista === "agentes" && (
            <AgentMap
              store={store}
              sessionPath={sessionPath}
              account={account}
              className="mx-auto max-w-[1000px]"
              onAbrirAba={
                sessionPath
                  ? () => {
                      const st = store.getState();
                      useApp.getState().open({
                        kind: "agents",
                        target: { account, project, session: { id: st.sessionId ?? "", path: sessionPath, title: st.title } },
                        chatTab: tab,
                      });
                    }
                  : undefined
              }
            />
          )}
        </div>
        {vista === "conversa" && <UltimaPergunta miolo={miolo} />}
        {/* `relative` é obrigatório: o aviso `sr-only` do `PermissionPanel` é `position: absolute`.
            Sem um ancestral posicionado AQUI, ele escapa do recorte desta área e fica parado lá
            embaixo, na altura do fim da transcrição, deixando o painel da aba (que é
            `overflow-hidden`) com milhares de px roláveis. Aí qualquer `scrollIntoView` ou foco
            empurrava a conversa inteira para cima e sobrava um vazio embaixo do composer. */}
        <div ref={miolo} onScroll={aoRolar} className={cn("relative min-h-0 flex-1 overflow-x-hidden overflow-y-auto py-4 pb-8", vista !== "conversa" && "hidden")}>
          <ErroDeCarga />
          <Vazio project={project} />
          <Lista />
          {/* Cauda: o que está acontecendo AGORA (bloco em streaming e decisões pendentes). */}
          <div className="mx-auto flex w-full max-w-[880px] flex-col gap-2.5 px-6 pt-2.5">
            <BlocoAoVivo />
            <Pendentes />
            <PermissionPanel />
          </div>
        </div>

      </div>

      <AutoScroll onTick={seguirFim} />
      {/* "Ir para o fim" mora na faixa de atividade do composer, FORA da área que rola: antes ele
          flutuava sobre a conversa e cobria o texto da mensagem embaixo dele (auditoria, P1). */}
      <Composer
        irAoFim={
          mostrarIrAoFim && vista === "conversa"
            ? () => {
                colado.current = true;
                setMostrarIrAoFim(false);
                rolarAoFim();
              }
            : undefined
        }
      />
    </div>
  );
}

/* =============================================================================================
   Cabeçalho
   ============================================================================================= */

function Cabecalho({
  nomeConta,
  cor,
  project,
  nomeProjeto,
  vista,
  onVista,
}: {
  nomeConta: string;
  cor: string;
  project: string;
  nomeProjeto: string;
  vista: "conversa" | "agentes";
  onVista: (v: "conversa" | "agentes") => void;
}) {
  /** Quantas chamadas `Agent`/`Task` a conversa tem. Número: não re-renderiza por token. */
  const chamadas = useChat((s) => s.entries.reduce((n, e) => n + (e.item.kind === "tool" && (e.item.name === "Agent" || e.item.name === "Task") ? 1 : 0), 0));
  // Sub-agente criado por OUTRO sub-agente não aparece como chamada na transcrição desta conversa,
  // mas está na pasta `subagents/` (a lista da loja). O maior dos dois bate com o total do mapa.
  const noDisco = useChat((s) => s.subagents.length);
  const agentes = Math.max(chamadas, noDisco);
  const agentesVivos = useChat((s) => Object.keys(s.subagentLive).length);
  const title = useChat((s) => s.title);
  const sessionId = useChat((s) => s.sessionId);
  const sessionPath = useChat((s) => s.sessionPath);
  const mode = useChat((s) => s.mode);
  const actualModel = useChat((s) => s.actualModel);
  const started = useChat((s) => s.started);
  const starting = useChat((s) => s.starting);
  const version = useChat((s) => s.version);
  const lastResult = useChat((s) => s.lastResult);
  const historyLoading = useChat((s) => s.historyLoading);
  const loadHistory = useChat((s) => s.loadHistory);

  // Modo com cor: aceitar edições é "ok", plan é informativo, bypass é perigo.
  const tomDoModo = mode === "acceptEdits" ? "ok" : mode === "plan" ? "info" : mode === "bypassPermissions" ? "danger" : "neutral";

  const estatisticas = lastResult && (
    <Tooltip
      content={
        `Último turno: ${(lastResult.duration_ms / 1000).toFixed(1).replace(".", ",")}s, ${lastResult.num_turns} turno(s)\n` +
        `Entrada ${lastResult.input_tokens} · saída ${lastResult.output_tokens} · cache lido ${lastResult.cache_read_tokens} · cache gravado ${lastResult.cache_write_tokens}\n` +
        `Custo equivalente na API: US$ ${lastResult.cost_usd.toFixed(4)}`
      }
    >
      <span className="tabular text-xs text-muted">
        {fmtTokens(lastResult.input_tokens + lastResult.output_tokens + lastResult.cache_read_tokens + lastResult.cache_write_tokens)} tokens ·{" "}
        {(lastResult.duration_ms / 1000).toFixed(1).replace(".", ",")}s
      </span>
    </Tooltip>
  );

  return (
    // `flex-wrap` + largura mínima no título: em janela estreita o bloco da direita DESCE de
    // linha. Antes ele não encolhia e esmagava a coluna do título até os itens se sobreporem.
    <header className="flex shrink-0 flex-wrap items-center gap-x-3 gap-y-2 border-b border-line px-5 py-3">
      <div className="min-w-[min(100%,260px)] flex-1">
        <h2 className="ellipsis text-lg font-semibold text-fg" title={title}>
          {title}
        </h2>
        {/* `flex-wrap`: em janela estreita os itens descem de linha em vez de se sobreporem. */}
        <div className="mt-0.5 flex min-w-0 flex-wrap items-center gap-x-1.5 gap-y-1 text-xs text-muted">
          <ContaDoPlano nomeConta={nomeConta} cor={cor} />
          <span aria-hidden>·</span>
          <Tooltip content={`${project}\nClique para abrir a pasta no Explorer`}>
            <button
              type="button"
              onClick={() => void api.revealPath(project).catch((e) => fail("Abrir a pasta", e))}
              className="ellipsis flex min-w-0 cursor-pointer items-center gap-1 rounded-xs hover:text-fg hover:underline hover:underline-offset-2"
            >
              <Folder size={11} className="shrink-0" />
              {nomeProjeto}
            </button>
          </Tooltip>
          {sessionId && (
            <>
              <span aria-hidden>·</span>
              {/* `shrink-0` no invólucro: o padrão dele é `min-w-0`, e aí o id encolhia e a
                  etiqueta do modo ficava por cima. */}
              <Tooltip content={`Sessão ${sessionId}`} className="inline-flex shrink-0">
                <code className="flex shrink-0 items-center gap-0.5 rounded-xs bg-surface-3 px-1.5 text-2xs">
                  <Hash size={9} />
                  {sessionId.slice(0, 8)}
                </code>
              </Tooltip>
            </>
          )}
          <span aria-hidden>·</span>
          <Badge tone={tomDoModo}>{modeLabel(mode)}</Badge>
          {actualModel && <Badge tone="neutral">{actualModel}</Badge>}
        </div>
      </div>

      <div className="ml-auto flex max-w-full shrink-0 flex-wrap items-center justify-end gap-2">
        {/* Pastas de contexto da sessão (scratchpad, imagens, saídas...): abre ao passar o mouse. */}
        <ContextFolders project={project} sessionId={sessionId} sessionPath={sessionPath} />
        {/* As duas "abas" da conversa: a transcrição e o Mapa de agentes. A contagem é a mesma do
            mapa, e o ponto pulsando avisa que há sub-agente rodando sem precisar abrir. */}
        <Segmented
          size="sm"
          // Alvo de clique ≥24 px de altura (WCAG 2.5.8); o `sm` sozinho dá 20.
          className="*:min-h-6"
          ariaLabel="Ver a conversa ou o mapa de agentes"
          value={vista}
          onChange={onVista}
          options={[
            { value: "conversa", label: "Conversa", icon: MessageSquare },
            {
              value: "agentes",
              icon: Network,
              title: agentes ? `${agentes} agente(s) nesta conversa` : "Nenhum agente ainda",
              label: (
                <span className="flex items-center gap-1">
                  Agentes
                  {agentes > 0 && <span className="tabular rounded-xs bg-surface-4 px-1 text-2xs text-fg-2">{agentes}</span>}
                  {agentesVivos > 0 && <span className="pulse-dot inline-block h-1.5 w-1.5 rounded-full bg-acc" aria-label={`${agentesVivos} rodando`} />}
                </span>
              ),
            },
          ]}
        />
        {estatisticas}
        <Tooltip
          content={
            started
              ? `Processo do Claude ativo nesta aba${version ? ` (Claude Code ${version})` : ""}`
              : "Sem processo nesta aba (sobe no próximo envio)"
          }
        >
          <Badge tone={started ? "ok" : "neutral"}>
            <span className={cn("inline-block h-1.5 w-1.5 rounded-full", started ? "bg-ok-text pulse-dot" : "bg-muted")} />
            {starting ? "iniciando…" : started ? "ativo" : "parado"}
          </Badge>
        </Tooltip>
        {!started && sessionPath && (
          <Tooltip content="Recarregar a transcrição do disco">
            <IconButton icon={RefreshCw} label="Recarregar" tone="outline" size={28} disabled={historyLoading} onClick={loadHistory} className={cn(historyLoading && "spin-slow")} />
          </Tooltip>
        )}
      </div>
    </header>
  );
}

/**
 * Conta da conversa no cabeçalho. Clicar escolhe qual PLANO a conversa consome, a qualquer
 * momento (não só quando o limite estoura). A pasta, o histórico e a memória continuam os da
 * conta dona; muda só a credencial com que o processo sobe (ver `switchBilling`).
 */
function ContaDoPlano({ nomeConta, cor }: { nomeConta: string; cor: string }) {
  const conta = useChat((s) => s.account);
  const billing = useChat((s) => s.billing);
  const switchBilling = useChat((s) => s.switchBilling);
  const contas = useApp((s) => s.accounts);
  const [aberto, setAberto] = useState(false);
  const botao = useRef<HTMLButtonElement>(null);
  const pagando = billing ?? conta;
  const pagador = contas.find((a) => a.id === pagando);

  const itens: MenuEntry[] = [
    ...contas.map((a): MenuEntry => {
      const dona = a.id === conta;
      const semLogin = !dona && !hasLogin(a);
      return {
        icon: a.id === pagando ? Check : undefined,
        disabled: semLogin,
        onSelect: () => switchBilling(dona ? null : a.id),
        label: (
          <span className="flex min-w-0 items-center gap-1.5">
            <Dot color={a.color} />
            <span className="ellipsis">{a.name}</span>
            {dona && <span className="shrink-0 text-2xs text-muted">dona da pasta</span>}
            {semLogin && <span className="shrink-0 text-2xs text-muted">sem login</span>}
          </span>
        ),
      };
    }),
    "sep",
    { label: <span className="text-2xs text-muted">Muda só quem paga. O histórico continua nesta pasta.</span>, disabled: true, onSelect: () => undefined },
  ];

  return (
    <>
      <button
        ref={botao}
        type="button"
        onClick={() => setAberto((v) => !v)}
        aria-haspopup="menu"
        aria-expanded={aberto}
        title="Escolher qual plano esta conversa consome"
        className="press -mx-1 flex shrink-0 cursor-pointer items-center gap-1.5 rounded-sm px-1 font-semibold text-fg-2 hover:bg-row-hover hover:text-fg"
      >
        <Dot color={cor} />
        {nomeConta}
        {billing && pagador && (
          <span className="flex items-center gap-1 font-normal text-accent-text">
            <ArrowRightLeft size={11} />
            plano {pagador.name}
          </span>
        )}
        <ChevronDown size={11} className="text-muted" />
      </button>
      <Menu open={aberto} anchor={botao.current} onClose={() => setAberto(false)} items={itens} label="Plano desta conversa" width={300} align="start" />
    </>
  );
}

/* =============================================================================================
   Faixas de aviso (processo encerrado, limite do plano)
   ============================================================================================= */

function Avisos() {
  const exited = useChat((s) => s.exited);
  const rate = useChat((s) => s.rate);
  const restart = useChat((s) => s.restart);
  const dismissExit = useChat((s) => s.dismissExit);
  const dismissRate = useChat((s) => s.dismissRate);
  const [verStderr, setVerStderr] = useState(false);
  // Plano emprestado (continuar a conversa consumindo o plano de outra conta).
  const conta = useChat((s) => s.account);
  const billing = useChat((s) => s.billing);
  const billingExpires = useChat((s) => s.billingExpires);
  const switchBilling = useChat((s) => s.switchBilling);
  const contas = useApp((s) => s.accounts);
  const nome = (id: string) => contas.find((a) => a.id === id)?.name ?? id;
  // Para onde dá para ir: contas com login que não são a que está pagando agora.
  const alternativas = contas.filter((a) => a.id !== (billing ?? conta) && a.id !== conta && hasLogin(a));
  const expira =
    billingExpires != null
      ? ` · credencial emprestada válida até ${new Date(billingExpires).toLocaleTimeString("pt-BR", { hour: "2-digit", minute: "2-digit" })}`
      : "";

  const tipoDoLimite =
    rate?.limit_type === "five_hour"
      ? "da janela de 5h"
      : rate?.limit_type === "seven_day"
        ? "semanal"
        : rate?.limit_type === "seven_day_overage_included"
          ? "semanal (com uso extra)"
          : rate?.limit_type === "seven_day_opus"
          ? "semanal (Opus)"
          : rate?.limit_type === "seven_day_sonnet"
            ? "semanal (Sonnet)"
            : "do plano";
  const bloqueado = rate?.status === "rejected";
  const porcento = rate?.utilization != null ? ` ${Math.round(rate.utilization * 100)}%` : "";
  const reinicia =
    rate?.resets_at != null
      ? ` · reinicia ${new Date(rate.resets_at * 1000).toLocaleString("pt-BR", { day: "2-digit", month: "2-digit", hour: "2-digit", minute: "2-digit" })}`
      : "";

  return (
    <AnimatePresence initial={false}>
      {exited && (
        <motion.div
          key="saiu"
          initial={{ opacity: 0, height: 0 }}
          animate={{ opacity: 1, height: "auto" }}
          exit={{ opacity: 0, height: 0 }}
          transition={pop}
          className="shrink-0 overflow-hidden"
        >
          <div className="mx-5 mt-2 flex flex-col gap-1.5 rounded-md border border-warn-text/45 bg-warn-soft px-3 py-2 text-sm">
            <div className="flex flex-wrap items-center gap-2">
              <TriangleAlert size={14} className="shrink-0 text-warn-text" />
              <strong className="text-warn-text">O processo do Claude terminou{exited.code != null ? ` (código ${exited.code})` : ""}.</strong>
              <span className="text-xs text-muted">A conversa continua salva; reinicie para seguir.</span>
              <span className="flex-1" />
              <Button variant="secondary" size="xs" icon={RotateCcw} onClick={restart}>
                Reiniciar
              </Button>
              <Button variant="subtle" size="xs" onClick={dismissExit}>
                Dispensar
              </Button>
            </div>
            {exited.stderr.length > 0 && (
              <>
                <button type="button" onClick={() => setVerStderr((v) => !v)} className="press self-start text-xs text-accent-text hover:underline">
                  {verStderr ? "esconder a saída de erro" : "ver a saída de erro (stderr)"}
                </button>
                <AnimatePresence initial={false}>
                  {verStderr && (
                    <motion.pre
                      initial={{ opacity: 0, height: 0 }}
                      animate={{ opacity: 1, height: "auto" }}
                      exit={{ opacity: 0, height: 0 }}
                      transition={pop}
                      className="m-0 max-h-[220px] overflow-auto rounded-md border border-line bg-surface-2 px-2.5 py-2 font-mono text-xs whitespace-pre-wrap text-fg-2"
                    >
                      {exited.stderr.join("\n")}
                    </motion.pre>
                  )}
                </AnimatePresence>
              </>
            )}
          </div>
        </motion.div>
      )}

      {rate && (
        <motion.div
          key="limite"
          initial={{ opacity: 0, height: 0 }}
          animate={{ opacity: 1, height: "auto" }}
          exit={{ opacity: 0, height: 0 }}
          transition={pop}
          className="shrink-0 overflow-hidden"
        >
          <div
            className={cn(
              "mx-5 mt-2 flex items-center gap-2 rounded-md border px-3 py-2 text-sm",
              bloqueado ? "border-danger-text/45 bg-danger-soft text-danger-text" : "border-warn-text/45 bg-warn-soft text-warn-text",
            )}
          >
            <TriangleAlert size={14} className="shrink-0" />
            <span className="min-w-0 flex-1">
              {bloqueado ? `Limite ${tipoDoLimite} atingido${porcento}${reinicia}` : `Limite ${tipoDoLimite} perto do fim:${porcento} usado${reinicia}`}
            </span>
            {alternativas.map((a) => (
              <Button
                key={a.id}
                variant="secondary"
                size="xs"
                icon={ArrowRightLeft}
                onClick={() => switchBilling(a.id)}
                title={`Reinicia esta conversa usando o plano da conta ${a.name}. O histórico continua aqui, sem cópia.`}
              >
                Continuar com {a.name}
              </Button>
            ))}
            <IconButton icon={X} label="Dispensar o aviso de limite" size={22} onClick={dismissRate} />
          </div>
        </motion.div>
      )}

      {billing && (
        <motion.div
          key="plano"
          initial={{ opacity: 0, height: 0 }}
          animate={{ opacity: 1, height: "auto" }}
          exit={{ opacity: 0, height: 0 }}
          transition={pop}
          className="shrink-0 overflow-hidden"
        >
          <div className="mx-5 mt-2 flex items-center gap-2 rounded-md border border-line bg-surface-2 px-3 py-2 text-sm text-fg-2">
            <ArrowRightLeft size={14} className="shrink-0 text-accent-text" />
            <span className="min-w-0 flex-1">
              Usando o plano da conta <strong className="text-fg">{nome(billing)}</strong>. O histórico continua em {nome(conta)}
              {expira}.
            </span>
            <Button variant="secondary" size="xs" onClick={() => switchBilling(null)}>
              Voltar para {nome(conta)}
            </Button>
          </div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}

/**
 * A última mensagem do usuário, pregada no topo ENQUANTO o Claude responde.
 *
 * Numa resposta longa a pergunta rola para fora da tela em segundos, e quem acompanha o
 * trabalho perde a referência do que foi pedido. A faixa aparece só quando as duas coisas valem:
 * há turno em andamento e a bolha original saiu da vista (com ela na tela seria duplicata).
 * Quando o turno termina, some. Clicar leva até a mensagem.
 *
 * Fica FORA da área rolável, como irmã dela: não cobre conteúdo nem entra na conta do
 * auto-scroll.
 */
function UltimaPergunta({ miolo }: { miolo: React.RefObject<HTMLDivElement | null> }) {
  const busy = useChat((s) => s.busy);
  // Seletores devolvem primitivos (chave, html, contagem): identidade estável entre renders.
  const ultima = (s: { entries: { key: string; item: { kind: string } }[]; pendentes: { key: string; item: { kind: string } }[] }) =>
    [...s.pendentes].reverse().find((e) => e.item.kind === "user") ?? [...s.entries].reverse().find((e) => e.item.kind === "user");
  const chave = useChat((s) => ultima(s)?.key ?? null);
  const html = useChat((s) => {
    const it = ultima(s)?.item as { html?: string } | undefined;
    return it?.html ?? "";
  });
  const imagens = useChat((s) => {
    const it = ultima(s)?.item as { images?: number } | undefined;
    return it?.images ?? 0;
  });
  const [fora, setFora] = useState(false);

  // A bolha original está à vista? Observa a própria bolha dentro da área rolável.
  useEffect(() => {
    if (!busy || !chave) {
      setFora(false);
      return;
    }
    const raiz = miolo.current;
    const alvo = raiz?.querySelector(`[data-user-msg="${CSS.escape(chave)}"]`);
    if (!raiz || !alvo) {
      setFora(false);
      return;
    }
    const obs = new IntersectionObserver(([e]) => setFora(!!e && !e.isIntersecting), { root: raiz });
    obs.observe(alvo);
    return () => obs.disconnect();
  }, [busy, chave, miolo]);

  const irAte = () => miolo.current?.querySelector(`[data-user-msg="${CSS.escape(chave ?? "")}"]`)?.scrollIntoView({ block: "start", behavior: "smooth" });

  return (
    <AnimatePresence initial={false}>
      {busy && fora && chave && (
        <motion.div
          key="ultima"
          initial={{ opacity: 0, height: 0 }}
          animate={{ opacity: 1, height: "auto" }}
          exit={{ opacity: 0, height: 0 }}
          transition={pop}
          className="shrink-0 overflow-hidden border-b border-line"
        >
          <div className="mx-auto flex w-full max-w-[880px] justify-end px-6 py-2">
            <button
              type="button"
              onClick={irAte}
              title="Sua última mensagem (clique para ir até ela)"
              className="press flex max-w-[85%] min-w-0 cursor-pointer items-start gap-2 rounded-lg rounded-br-xs border border-acc-line bg-acc-soft px-3.5 py-1.5 text-left"
            >
              {/* Até três linhas: é lembrete, não a mensagem inteira. */}
              <span className="prose max-h-[4.6em] min-w-0 overflow-hidden" dangerouslySetInnerHTML={{ __html: html }} />
              {imagens > 0 && <Badge tone="neutral">{imagens} imagem(ns)</Badge>}
            </button>
          </div>
        </motion.div>
      )}
    </AnimatePresence>
  );
}

/* =============================================================================================
   Miolo: erro, vazio, lista, bloco ao vivo, auto-scroll
   ============================================================================================= */

function ErroDeCarga() {
  const loadError = useChat((s) => s.loadError);
  if (!loadError) return null;
  return (
    <div className="mx-auto mb-3 w-full max-w-[880px] px-6">
      <div role="alert" className="flex items-start gap-2 rounded-md border border-danger-text/35 bg-danger-soft px-3 py-2 text-sm text-danger-text">
        <TriangleAlert size={14} className="mt-0.5 shrink-0" />
        <span className="min-w-0">Não deu para ler a transcrição: {loadError}</span>
      </div>
    </div>
  );
}

function Vazio({ project }: { project: string }) {
  const nenhum = useChat((s) => s.entries.length === 0);
  const busy = useChat((s) => s.busy);
  const semSessao = useChat((s) => s.sessionPath == null);
  if (!nenhum || busy || !semSessao) return null;
  return (
    <EmptyState
      icon={Bot}
      plain
      className="mt-[12vh]"
      title="Nova conversa"
      description={
        <>
          Em <code className="rounded-xs bg-surface-3 px-1">{project}</code>
          <br />
          Digite <kbd className="rounded-xs bg-surface-3 px-1 font-mono">/</kbd> para comandos e skills,{" "}
          <kbd className="rounded-xs bg-surface-3 px-1 font-mono">@</kbd> para mencionar arquivos, cole ou arraste imagens.{" "}
          <kbd className="rounded-xs bg-surface-3 px-1 font-mono">Shift+Tab</kbd> troca o modo de permissão.
        </>
      }
    />
  );
}

/** Assina só `entries`: um `text_delta` não passa por aqui. */
function Lista() {
  const entries = useChat((s) => s.entries);
  return <TranscriptList entries={entries} />;
}

/**
 * Converte um tamanho em BYTES de UTF-8 no índice correspondente da string JS (UTF-16).
 *
 * O `len` do `stream_html` é contado pelo Rust, em bytes. A string aqui é UTF-16. Fatiar por
 * `len` direto cortaria a cauda no lugar errado em qualquer resposta com acento — e uma resposta
 * em português tem acento na primeira linha.
 */
function indiceDeBytes(s: string, bytes: number): number {
  let b = 0;
  let i = 0;
  while (i < s.length) {
    if (b >= bytes) return i;
    const cp = s.codePointAt(i)!;
    b += cp < 0x80 ? 1 : cp < 0x800 ? 2 : cp < 0x10000 ? 3 : 4;
    i += cp > 0xffff ? 2 : 1;
  }
  return s.length;
}

/** Markdown já renderizado + o resto ainda cru + cursor. */
function htmlAoVivo(b: LiveBlock): string {
  const { len, html } = b.html ?? { len: 0, html: "" };
  const cauda = b.raw.slice(indiceDeBytes(b.raw, len));
  const fim = `<span class="raw-tail">${esc(cauda)}</span><span class="chat-cursor"></span>`;
  // O cursor fica no fim do último parágrafo, e não numa linha própria depois dele.
  const limpo = html.trimEnd();
  return limpo.endsWith("</p>") ? `${limpo.slice(0, -4)}${fim}</p>` : `${html}${fim}`;
}

function BlocoAoVivo() {
  const live = useChat((s) => s.live);
  if (!live) return null;
  const html = htmlAoVivo(live);
  const Icone = thinkingIcon;

  if (live.thinking) {
    return (
      <motion.div variants={viewVariants} initial="initial" animate="animate" className="chat-thinking overflow-hidden rounded-lg border border-line bg-surface-2">
        <div className="flex items-center gap-2 px-2.5 py-1.5 text-xs text-muted italic">
          <Icone size={13} className="breathe" />
          Pensando…
        </div>
        <div className="prose px-3.5 pb-2.5 text-sm text-fg-2" dangerouslySetInnerHTML={{ __html: html }} />
      </motion.div>
    );
  }
  return (
    <motion.div variants={viewVariants} initial="initial" animate="animate" className="flex flex-col gap-1">
      <div className="text-xs text-muted">Claude</div>
      <div className="prose min-w-0" dangerouslySetInnerHTML={{ __html: html }} />
    </motion.div>
  );
}

/**
 * Mensagens mandadas NO MEIO de um turno.
 *
 * Ficam aqui, depois do bloco em streaming, e não na transcrição: quem aperta `Enter` enquanto
 * o Claude escreve espera ver a própria mensagem ABAIXO do que já está na tela. No fim do turno
 * a loja escoa esta lista para a transcrição, já atrás da resposta — que é a ordem do disco.
 */
function Pendentes() {
  const pendentes = useChat((s) => s.pendentes);
  if (!pendentes.length) return null;
  return (
    <AnimatePresence initial={false}>
      {pendentes.map((e) => (
        <motion.div key={e.key} variants={rowVariants} initial="initial" animate="animate" exit="exit" transition={slide} className="min-w-0">
          <ItemView item={e.item} entryKey={e.key} />
        </motion.div>
      ))}
    </AnimatePresence>
  );
}

/**
 * Auto-scroll: acompanha o fim da conversa enquanto o usuário não rolar para cima.
 *
 * Componente separado e que NÃO RENDERIZA NADA de propósito: ele re-renderiza a cada token
 * (assina o tamanho do bloco em streaming), e isso só é barato porque a árvore dele é vazia.
 */
function AutoScroll({ onTick }: { onTick: () => void }) {
  const quantos = useChat((s) => s.entries.length);
  const ultimo = useChat((s) => {
    const e = s.entries[s.entries.length - 1];
    // Assinatura do último item: o card de ferramenta ganhando resultado também cresce a lista.
    return e ? `${e.key}:${e.item.kind === "tool" ? (e.item.result?.html.length ?? -1) : 0}` : "";
  });
  const tamanhoAoVivo = useChat((s) => s.live?.raw.length ?? -1);
  const pedidos = useChat((s) => s.perms.length);
  const naCauda = useChat((s) => s.pendentes.length);
  const busy = useChat((s) => s.busy);

  useEffect(() => {
    onTick();
  }, [quantos, ultimo, tamanhoAoVivo, pedidos, naCauda, busy, onTick]);

  return null;
}
