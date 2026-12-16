/**
 * Estado de UMA aba de chat. Porte da struct `Chat` de `ui-leptos/src/chat/mod.rs`, onde cada
 * campo era um `RwSignal`.
 *
 * ===== POR QUE UMA LOJA ZUSTAND POR ABA, E NÃO `useState` =====
 * Durante o streaming o backend manda um `text_delta` por token. Com `useState` no componente
 * de topo, cada delta re-renderizaria a transcrição inteira (centenas de itens com
 * `dangerouslySetInnerHTML`) 60 vezes por segundo. Com uma loja, cada componente assina **a
 * fatia que usa** (`useChat(s => s.live)`), e um delta só re-renderiza o bloco em streaming.
 * É o que o Leptos dava de graça com sinais; em React a loja é o equivalente mais próximo.
 *
 * A loja é criada no `ChatView` e vive enquanto a aba existir (o `App` mantém as abas montadas,
 * só esconde a inativa — então processo, streaming e rolagem seguem em segundo plano).
 *
 * ===== CONTRATOS COM A CASCA (obrigatórios, do briefing) =====
 * - `useApp.setBusy(tab, bool)` liga/desliga o pulso na aba e o texto da barra de status.
 *   Passa SEMPRE por [`marcarOcupado`], que escreve nos dois lugares — inclusive no caminho de
 *   erro, que é onde é fácil esquecer e deixar a aba pulsando para sempre.
 * - `useApp.retitle(tab, kind)` quando o CLI gera o título (ou quando a conversa nova ganha um
 *   `.jsonl`), para a aba deixar de ser "Nova conversa".
 */

import { createStore, type StoreApi } from "zustand/vanilla";
import { toast } from "sonner";
import { errMsg } from "../lib/tauri";
import { useApp } from "../stores/app";
import type { Item, SessionRef, SubagentInfo } from "../lib/types";
import { chatApi, ensureSyntaxCss, subscribe, unsubscribe } from "./api";
import { SUBAGENT_TAIL } from "./types";
import type { ChatEvent, CommandView, Entry, ExitInfo, ImageAtt, LiveBlock, ModelView, Outgoing, PermissionView, RateInfo, ResultView, SubagentLive } from "./types";

/** Linhas de stderr guardadas para o aviso de processo encerrado. */
const STDERR_KEEP = 60;

function nowIso(): string {
  return new Date().toISOString();
}

/** Texto cru para dentro de HTML. */
function escapar(text: string): string {
  return text.replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]!);
}

/* =============================================================================================
   Forma da loja
   ============================================================================================= */

export interface ChatState {
  /** Id da aba no `useApp` (para `setBusy` e `retitle`). */
  readonly tab: number;
  /** Id da aba no BACKEND: único por montagem, é a chave de `chat_*` e do `chat-event`. */
  readonly tabKey: string;
  readonly account: string;
  readonly project: string;

  entries: Entry[];
  /**
   * Mensagens mandadas NO MEIO de um turno, ainda não escoadas para a transcrição.
   *
   * Ficam separadas porque são desenhadas depois do bloco em streaming: quem manda enquanto o
   * Claude escreve espera ver a própria mensagem **abaixo** do que já está na tela. No fim do
   * turno elas entram na transcrição, atrás da resposta — a mesma ordem que vai para o disco.
   */
  pendentes: Entry[];
  /** Bloco em streaming (texto ou raciocínio). `null` entre blocos. */
  live: LiveBlock | null;
  thinkingTokens: number;
  perms: PermissionView[];
  busy: boolean;
  /** `requesting` | `compacting` | `null` (`system/status`). */
  status: string | null;
  /** Há processo do Claude rodando para esta aba. */
  started: boolean;
  starting: boolean;
  sessionId: string | null;
  sessionPath: string | null;
  subagents: SubagentInfo[];
  /**
   * Sub-agentes trabalhando AGORA, por `tool_use_id` da chamada `Task`.
   *
   * Por id, nunca global: `Task` em paralelo é comum. Some quando o `tool_result` do `Task`
   * chega — daí em diante o cartão mostra o resultado e o botão da transcrição completa.
   */
  subagentLive: Record<string, SubagentLive>;
  title: string;
  /** Modelo PEDIDO (`""` = padrão da conta). */
  model: string;
  /** Modelo real informado pelo CLI (`system/init`). */
  actualModel: string | null;
  mode: string;
  effort: string;
  exited: ExitInfo | null;
  lastResult: ResultView | null;
  queue: Outgoing[];
  commands: CommandView[];
  models: ModelView[];
  capsLoading: boolean;
  bypassAllowed: boolean;
  /**
   * Plano emprestado: id da conta cuja credencial o processo usa, sem sair da pasta (e do
   * histórico) desta conversa. `null` = o plano da própria conta. Vale até a aba fechar.
   */
  billing: string | null;
  /** Quando o token emprestado expira (ms). Depois disso a conversa precisa reiniciar. */
  billingExpires: number | null;
  stderr: string[];
  rate: RateInfo | null;
  loadError: string | null;
  version: string | null;
  historyLoading: boolean;
  /**
   * Imagens que o USUÁRIO anexou nesta sessão, por chave de entrada. O backend devolve a
   * mensagem renderizada só com a CONTAGEM de imagens (o markdown é sanitizado e nunca tem
   * `<img>`), então os pixels do que acabou de ser enviado só existem aqui. As do histórico vêm
   * de `chat_message_images`, sob demanda.
   */
  sentImages: Record<string, ImageAtt[]>;

  // ---- ações ----
  onEvent: (ev: ChatEvent) => void;
  /** Manda agora, mesmo com turno em andamento (é o que o `Enter` faz). */
  submit: (text: string, images: ImageAtt[]) => void;
  /** Guarda para mandar quando o turno atual acabar (só por clique explícito). */
  enqueue: (text: string, images: ImageAtt[]) => void;
  interrupt: () => void;
  changeMode: (m: string) => void;
  changeModel: (v: string) => void;
  changeEffort: (v: string) => void;
  restart: () => void;
  /**
   * Fecha o processo do Claude desta aba SEM reiniciar (a próxima mensagem retoma a sessão).
   * Serve para entregar a conversa a outro processo — o controle remoto, num terminal — sem
   * dois processos escrevendo na mesma sessão.
   */
  release: () => Promise<void>;
  /** Reinicia a conversa consumindo o plano de `id` (`null` = volta ao da própria conta). */
  switchBilling: (id: string | null) => void;
  loadCaps: () => void;
  loadHistory: () => void;
  loadSubagents: () => void;
  respondPermission: (requestId: string, decision: Record<string, unknown>) => void;
  dropFromQueue: (id: number) => void;
  dismissExit: () => void;
  dismissRate: () => void;
  /** Liga os eventos do backend a esta loja. Devolve a limpeza (desinscreve e fecha o processo). */
  attach: () => () => void;
}

export type ChatStore = StoreApi<ChatState>;

export interface ChatInit {
  tab: number;
  account: string;
  project: string;
  session: SessionRef | null;
}

/* =============================================================================================
   Construção
   ============================================================================================= */

export function createChat({ tab, account, project, session }: ChatInit): ChatStore {
  // Único por montagem: se a aba reiniciar o processo, o backend ainda distingue as sessões.
  const tabKey = `t${tab}-${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 7)}`;
  let proximoId = 1;
  const novoId = () => proximoId++;

  return createStore<ChatState>((set, get) => {
    /** Erro de comando: toast com contexto (o mesmo padrão de `stores/app.ts::fail`). */
    const falhar = (ctx: string, e: unknown) => toast.error(ctx, { description: errMsg(e) });

    /**
     * ÚNICO lugar que mexe em `busy`. Escreve na loja e na casca juntos — é o contrato do
     * briefing, e separar os dois é como se esquece de desligar o pulso num `catch`.
     */
    const marcarOcupado = (v: boolean) => {
      if (get().busy !== v) set({ busy: v });
      useApp.getState().setBusy(tab, v);
    };

    /** Insere ou substitui o item de chave `key` (o card da ferramenta ganhando o resultado). */
    const upsert = (key: string, item: Item) => {
      set((s) => {
        // De trás para frente: a chave repetida que interessa é sempre a mais recente.
        for (let i = s.entries.length - 1; i >= 0; i--) {
          if (s.entries[i]!.key === key) {
            const v = s.entries.slice();
            v[i] = { key, item };
            return { entries: v };
          }
        }
        return { entries: [...s.entries, { key, item }] };
      });
    };

    /** Aviso do próprio app na transcrição (erro de envio, retentativa da API...). */
    const aviso = (level: string, text: string) => {
      upsert(`notice-${novoId()}`, { kind: "system", ts: nowIso(), level, html: `<pre class="plain">${escapar(text)}</pre>` });
    };

    /** Avisa a casca do título novo, para a aba deixar de ser "Nova conversa". */
    const renomearAba = () => {
      const { sessionId, sessionPath, title } = get();
      if (!sessionId || !sessionPath) return;
      useApp.getState().retitle(tab, { kind: "chat", target: { account, project, session: { id: sessionId, path: sessionPath, title } } });
    };

    /**
     * Subida do processo em curso, se houver.
     *
     * Desde que o `Enter` passou a mandar na hora, dois envios seguidos chamam
     * `garantirProcesso` quase juntos. Sem esta memória os dois veriam `started === false` e
     * subiriam DOIS processos — e o `chat_start` do backend derruba o anterior quando recebe o
     * segundo, matando o turno que já estava andando.
     */
    let subindo: Promise<void> | null = null;

    /**
     * Serializa a ESCRITA no stdin do CLI.
     *
     * Com duas mensagens no ar ao mesmo tempo, duas chamadas de `chat_send` correm em paralelo
     * e a ordem em que o `claude.exe` recebe as linhas deixa de ser a ordem em que o usuário
     * digitou. Aqui cada envio espera o anterior terminar (dando certo ou errado).
     */
    let cauda: Promise<unknown> = Promise.resolve();
    const emSerie = <T,>(f: () => Promise<T>): Promise<T> => {
      const p = cauda.then(f, f);
      cauda = p.catch(() => undefined);
      return p;
    };

    /** Garante o processo do Claude (primeiro envio, ou reinício). */
    const garantirProcesso = (): Promise<void> => {
      if (get().started) return Promise.resolve();
      if (subindo) return subindo;
      subindo = subirProcesso().finally(() => {
        subindo = null;
      });
      return subindo;
    };

    const subirProcesso = async (): Promise<void> => {
      set({ starting: true });
      const vazio = (s: string) => (s ? s : null);
      const { model, mode, effort, sessionId, title, billing } = get();
      try {
        const info = await chatApi.start({
          tab_id: tabKey,
          account,
          cwd: project,
          resume: sessionId,
          model: vazio(model),
          permission_mode: vazio(mode),
          effort: vazio(effort),
          // "Nova conversa" não é título de verdade: o backend usa isto só em notificação.
          title: title === "Nova conversa" ? null : title,
          billing_account: billing,
        });
        set({
          starting: false,
          started: true,
          exited: null,
          stderr: [],
          bypassAllowed: info.bypass_allowed,
          billingExpires: info.billing_expires_ms,
          ...(info.permission_mode ? { mode: info.permission_mode } : null),
          ...(info.session_id ? { sessionId: info.session_id } : null),
          ...(info.model ? { actualModel: info.model } : null),
          // Com o processo vivo, os menus vêm da sessão (sem sondar o CLI de novo).
          commands: [],
        });
        get().loadCaps();
      } catch (e) {
        set({ starting: false });
        throw e;
      }
    };

    /** Insere/substitui na CAUDA (mensagens mandadas no meio de um turno). */
    const upsertPendente = (key: string, item: Item) => {
      set((s) => {
        const i = s.pendentes.findIndex((e) => e.key === key);
        if (i < 0) return { pendentes: [...s.pendentes, { key, item }] };
        const v = s.pendentes.slice();
        v[i] = { key, item };
        return { pendentes: v };
      });
    };

    /** Passa a cauda para a transcrição, no fim do turno. */
    const escoarPendentes = () => {
      set((s) => (s.pendentes.length ? { entries: [...s.entries, ...s.pendentes], pendentes: [] } : s));
    };

    /**
     * Manda a mensagem AGORA, mesmo com um turno em andamento.
     *
     * O protocolo aceita: `send_user` só escreve uma linha no stdin do `claude.exe`, e quem
     * decide se atende na hora ou termina o que está fazendo é o próprio Claude — é o
     * comportamento do Claude Code, e foi o que o usuário pediu. A fila continua existindo, mas
     * só por clique explícito ([`enqueue`]).
     */
    const enviarAgora = (text: string, images: ImageAtt[]) => {
      // Mostra a mensagem na hora; o HTML definitivo vem do backend logo depois.
      const key = `local-${novoId()}`;
      const provisorio: Item = {
        kind: "user",
        uuid: "",
        ts: nowIso(),
        html: `<p style="white-space:pre-wrap">${escapar(text.trim())}</p>`,
        images: images.length,
      };
      /**
       * Mandou no meio do turno: a mensagem vai para a CAUDA, que é desenhada DEPOIS do bloco
       * em streaming. Pô-la direto na transcrição a deixaria acima de um texto que o Claude
       * começou a escrever antes dela — e, pior, numa ordem diferente da que vai para o disco.
       * No fim do turno a cauda escoa para a transcrição, já depois da resposta.
       */
      const naCauda = get().busy;
      /**
       * Põe o item onde ele JÁ ESTIVER, porque a cauda pode escoar entre a mensagem provisória
       * e a versão renderizada que volta do backend. Sem esta checagem, a segunda chamada
       * criaria uma cópia na cauda de uma mensagem que já tinha ido para a transcrição.
       */
      const por = (item: Item) => {
        const st = get();
        if (st.pendentes.some((e) => e.key === key)) return upsertPendente(key, item);
        if (st.entries.some((e) => e.key === key)) return upsert(key, item);
        return naCauda ? upsertPendente(key, item) : upsert(key, item);
      };
      /**
       * Envio recusado (limite de consumo, processo que não subiu...): a mensagem FICA na
       * conversa, com o motivo logo abaixo dela. Só o toast fazia o texto sumir, e o usuário
       * perdia o que tinha escrito. O aviso entra na mesma lista da mensagem (transcrição ou
       * cauda), senão a cauda desenharia a mensagem DEPOIS do próprio aviso.
       */
      const recusada = (motivo: string) => {
        const item: Item = { kind: "system", ts: nowIso(), level: "error", html: `<pre class="plain">${escapar(`Mensagem não enviada. ${motivo}`)}</pre>` };
        const nota = { key: `notice-${novoId()}`, item };
        const depois = (v: Entry[]) => {
          const i = v.findIndex((e) => e.key === key);
          return i < 0 ? null : [...v.slice(0, i + 1), nota, ...v.slice(i + 1)];
        };
        set((st) => {
          const p = depois(st.pendentes);
          if (p) return { pendentes: p };
          const e = depois(st.entries);
          return { entries: e ?? [...st.entries, nota] };
        });
      };

      por(provisorio);
      if (images.length) set((s) => ({ sentImages: { ...s.sentImages, [key]: images } }));
      marcarOcupado(true);
      if (get().title === "Nova conversa" && text.trim()) {
        set({ title: text.trim().split(/\s+/).join(" ").slice(0, 80) });
      }

      return emSerie(async () => {
        try {
          await garantirProcesso();
        } catch (e) {
          // Os dois sentidos do contrato: liga ao enviar, DESLIGA no erro.
          marcarOcupado(false);
          falhar("Não foi possível iniciar o Claude", e);
          recusada(`Não foi possível iniciar o Claude: ${errMsg(e)}`);
          return;
        }
        try {
          por(await chatApi.send(tabKey, text, images));
        } catch (e) {
          // Só desliga o "ocupado" quando não havia turno rodando: se havia, ele continua, e
          // quem desliga é o `result` dele.
          if (!naCauda) marcarOcupado(false);
          falhar("Envio", e);
          recusada(errMsg(e));
        }
      });
    };

    /** Próxima da fila, depois do fim do turno. */
    const desenfileirar = () => {
      const [primeira, ...resto] = get().queue;
      if (!primeira) return;
      set({ queue: resto });
      get().submit(primeira.text, primeira.images);
    };

    /** Acrescenta um delta ao bloco em streaming (bloco novo se mudou o índice ou o tipo). */
    const delta = (index: number, text: string, thinking: boolean) => {
      set((s) => {
        const b = s.live;
        if (!b || b.index !== index || b.thinking !== thinking) {
          return { live: { index, thinking, raw: text, html: null } };
        }
        return { live: { ...b, raw: b.raw + text } };
      });
    };

    return {
      tab,
      tabKey,
      account,
      project,

      entries: [],
      pendentes: [],
      live: null,
      thinkingTokens: 0,
      perms: [],
      busy: false,
      status: null,
      started: false,
      starting: false,
      sessionId: session?.id ?? null,
      sessionPath: session?.path ?? null,
      subagents: [],
      subagentLive: {},
      title: session?.title ?? "Nova conversa",
      model: "",
      actualModel: null,
      mode: "default",
      effort: "",
      exited: null,
      lastResult: null,
      queue: [],
      commands: [],
      models: [],
      capsLoading: false,
      bypassAllowed: false,
      billing: null,
      billingExpires: null,
      stderr: [],
      rate: null,
      loadError: null,
      version: null,
      historyLoading: false,
      sentImages: {},

      /* ---------------------------------------------------------------------------------------
         Eventos do backend — porte 1 para 1 de `Chat::on_event`
         --------------------------------------------------------------------------------------- */
      onEvent: (ev) => {
        switch (ev.kind) {
          case "init": {
            const d = ev.data;
            set({
              ...(d.version ? { version: d.version } : null),
              ...(d.session_id ? { sessionId: d.session_id } : null),
              actualModel: d.model,
              ...(d.permission_mode ? { mode: d.permission_mode } : null),
            });
            break;
          }
          case "session": {
            const d = ev.data;
            set({ sessionId: d.session_id, ...(d.title ? { title: d.title } : null), ...(d.path ? { sessionPath: d.path } : null) });
            // A aba agora aponta para uma conversa de verdade (e ganha o título do CLI).
            if (d.path) renomearAba();
            break;
          }
          case "status":
            set({ status: ev.data.status, ...(ev.data.permission_mode ? { mode: ev.data.permission_mode } : null) });
            break;
          case "block_start": {
            const d = ev.data;
            if (d.block === "text" || d.block === "thinking") {
              set({ live: { index: d.index, thinking: d.block === "thinking", raw: "", html: null } });
            } else if (d.block === "tool_use" || d.block === "server_tool_use") {
              set({ live: null });
              // Card vazio na hora: o usuário vê "Rodando Bash…" antes do resultado chegar.
              if (d.tool_id && !get().entries.some((e) => e.key === d.tool_id)) {
                upsert(d.tool_id, { kind: "tool", id: d.tool_id, ts: nowIso(), name: d.tool_name ?? "?", summary: "", input_html: "", result: null });
              }
            }
            break;
          }
          case "text_delta":
            delta(ev.data.index, ev.data.text, false);
            break;
          case "thinking_delta":
            delta(ev.data.index, ev.data.text, true);
            break;
          case "stream_html": {
            const d = ev.data;
            set((s) => ({
              live: {
                index: s.live?.index ?? d.index,
                thinking: d.thinking,
                raw: s.live?.raw ?? "",
                html: { len: d.len, html: d.html },
              },
            }));
            break;
          }
          case "thinking_tokens":
            set({ thinkingTokens: ev.data.estimated });
            break;
          case "block_stop":
            set({ live: null });
            break;
          case "item": {
            const { key, item } = ev.data;
            /**
             * Chegou coisa nova do Claude: o que o usuário mandou no meio do turno já aconteceu
             * ANTES disto, então escoa a cauda primeiro e o item novo cai atrás dela. É o que
             * mantém a ordem da tela igual à ordem que o CLI grava no `.jsonl` — sem isto, as
             * mensagens do meio do turno só entravam no fim e apareciam depois das respostas
             * que elas mesmas provocaram.
             */
            escoarPendentes();
            // O item final (renderizado) substitui o bloco em streaming.
            if (item.kind === "assistant" || item.kind === "thinking") set({ live: null, thinkingTokens: 0 });
            upsert(key, item);
            // O `Task` terminou: apaga o "trabalhando" e relê a lista do disco, para o botão de
            // abrir a transcrição do sub-agente aparecer sem o usuário recarregar a conversa.
            if (item.kind === "tool" && item.result && get().subagentLive[item.id]) {
              set((s) => {
                const r = { ...s.subagentLive };
                delete r[item.id];
                return { subagentLive: r };
              });
              get().loadSubagents();
            }
            break;
          }

          /**
           * Sub-agente deu sinal de vida.
           *
           * Só o id tocado troca de identidade dentro de `subagentLive`, então os OUTROS
           * cartões `Task` não re-renderizam: `useChat(s => s.subagentLive[id])` continua
           * devolvendo o mesmo objeto para eles. É o que mantém barato o caminho quente.
           */
          case "subagent": {
            const d = ev.data;
            set((s) => {
              const atual = s.subagentLive[d.parent] ?? { steps: [], count: 0, running: null, failed: false, startedAt: Date.now() };
              const passo = { kind: d.kind, name: d.name, text: d.text, is_error: d.is_error };
              return {
                subagentLive: {
                  ...s.subagentLive,
                  [d.parent]: {
                    steps: [...atual.steps, passo].slice(-SUBAGENT_TAIL),
                    count: atual.count + 1,
                    running: d.kind === "tool" ? d.name : d.kind === "tool_result" ? null : atual.running,
                    failed: atual.failed || d.is_error,
                    startedAt: atual.startedAt,
                  },
                },
              };
            });
            break;
          }
          case "permission":
            set((s) => (s.perms.some((p) => p.request_id === ev.data.request_id) ? s : { perms: [...s.perms, ev.data] }));
            break;
          case "permission_cancelled":
            set((s) => ({ perms: s.perms.filter((p) => p.request_id !== ev.data.request_id) }));
            break;
          case "result":
            marcarOcupado(false);
            set({ status: null, live: null, thinkingTokens: 0, lastResult: ev.data });
            // A cauda entra na transcrição ATRÁS da resposta — a mesma ordem do disco.
            escoarPendentes();
            // O CLI pode ter criado sub-agentes neste turno.
            get().loadSubagents();
            desenfileirar();
            break;
          case "rate_limit": {
            const d = ev.data;
            set({ rate: d.status === "allowed" ? null : { status: d.status, limit_type: d.limit_type, resets_at: d.resets_at, utilization: d.utilization } });
            break;
          }
          case "notice":
            aviso(ev.data.level, ev.data.text);
            break;
          case "stderr":
            set((s) => ({ stderr: [...s.stderr, ev.data.line].slice(-STDERR_KEEP) }));
            break;
          case "exited": {
            marcarOcupado(false);
            // O processo morreu: a cauda não vai mais ser respondida, mas é mensagem do
            // usuário e não pode sumir da tela. E nenhum sub-agente sobreviveu ao processo.
            escoarPendentes();
            const { stderr } = get();
            set({
              subagentLive: {},
              started: false,
              status: null,
              live: null,
              perms: [],
              exited: { code: ev.data.code, stderr: ev.data.stderr.length ? ev.data.stderr : stderr },
            });
            break;
          }
        }
      },

      /* ---------------------------------------------------------------------------------------
         Ações do usuário
         --------------------------------------------------------------------------------------- */
      submit: (text, images) => {
        void enviarAgora(text, images);
      },

      enqueue: (text, images) => set((s) => ({ queue: [...s.queue, { id: novoId(), text, images }] })),

      interrupt: () => {
        if (!get().started) return;
        void chatApi.interrupt(tabKey).catch((e) => falhar("Interromper", e));
      },

      changeMode: (m) => {
        const anterior = get().mode;
        set({ mode: m });
        if (!get().started) return;
        void chatApi.setMode(tabKey, m).catch((e) => {
          falhar("Modo", e);
          set({ mode: anterior });
        });
      },

      changeModel: (v) => {
        set({ model: v });
        if (!get().started) return;
        void chatApi
          .setModel(tabKey, v || null)
          .then(() => toast.success(`Modelo: ${v || "padrão da conta"}`))
          .catch((e) => falhar("Modelo", e));
      },

      changeEffort: (v) => {
        set({ effort: v });
        if (!get().started) return;
        void chatApi.setEffort(tabKey, v || null).catch((e) => falhar("Esforço", e));
      },

      release: async () => {
        if (!get().started) return;
        await chatApi.close(tabKey);
        set({ started: false });
      },

      restart: () => {
        set({ started: false });
        void garantirProcesso()
          .then(() => toast.success("Processo do Claude reiniciado."))
          .catch((e) => falhar("Reiniciar", e));
      },

      switchBilling: (id) => {
        const anterior = get().billing;
        const alvo = id && id !== account ? id : null;
        if (alvo === anterior) return;
        const nome = (x: string) => useApp.getState().accounts.find((a) => a.id === x)?.name ?? x;
        // Sem processo ainda: só anota. A próxima mensagem já sobe com o plano escolhido, e
        // subir um processo agora, sem nada para mandar, seria trabalho à toa.
        if (!get().started && !get().starting) {
          set({ billing: alvo, rate: null });
          toast.success(alvo ? `A próxima mensagem usa o plano da conta ${nome(alvo)}.` : `A próxima mensagem usa o plano da conta ${nome(account)}.`);
          return;
        }
        // O aviso de limite era da conta antiga; o processo novo manda o dele se houver.
        set({ billing: alvo, rate: null, started: false });
        void garantirProcesso()
          .then(() => toast.success(alvo ? `Continuando com o plano da conta ${nome(alvo)}.` : `De volta ao plano da conta ${nome(account)}.`))
          .catch((e) => {
            // Não deixa a aba dizer que usa um plano que o processo não conseguiu pegar.
            set({ billing: anterior });
            falhar("Trocar de plano", e);
          });
      },

      /** Comandos, modelos e bypass. Uma vez por aba; pode sondar o CLI sem gastar tokens. */
      loadCaps: () => {
        const s = get();
        if (s.capsLoading || (s.commands.length > 0 && s.models.length > 0)) return;
        set({ capsLoading: true });
        void (async () => {
          try {
            set({ commands: await chatApi.commands(tabKey, account, project) });
          } catch (e) {
            falhar("Comandos", e);
          }
          try {
            set({ models: await chatApi.models(tabKey, account, project) });
          } catch {
            /* Sem a lista, o seletor fica só com "Modelo padrão" — não é motivo de erro na tela. */
          }
          set({ capsLoading: false });
        })();
      },

      /** Histórico do disco. Só enquanto não há processo: depois os itens chegam ao vivo. */
      loadHistory: () => {
        const { sessionPath, started, busy } = get();
        if (!sessionPath || started || busy) return;
        set({ historyLoading: true });
        void (async () => {
          // Sub-agentes ANTES do histórico, e a ordem importa: os cards `Task` consultam a lista
          // ao montar para já abrir o card que tem transcrição.
          get().loadSubagents();
          try {
            // `chat_history` traz os diffs; se falhar, a transcrição simples ainda serve.
            let t;
            try {
              t = await chatApi.history(sessionPath);
            } catch (e) {
              try {
                t = await chatApi.transcript(sessionPath);
              } catch {
                throw e;
              }
            }
            set({ entries: t.items.map((item, i) => ({ key: `h${i}`, item })), loadError: null });
          } catch (e) {
            set({ loadError: errMsg(e) });
          } finally {
            set({ historyLoading: false });
          }
        })();
      },

      loadSubagents: () => {
        const p = get().sessionPath;
        if (!p) return;
        void chatApi
          .subagents(p)
          .then((list) => set({ subagents: list }))
          .catch(() => undefined);
      },

      respondPermission: (requestId, decision) => {
        void chatApi
          .permission(tabKey, requestId, decision)
          // Só tira do painel quando o backend confirma: senão um erro deixaria o turno travado
          // esperando uma resposta que o usuário acha que já deu.
          .then(() => set((s) => ({ perms: s.perms.filter((p) => p.request_id !== requestId) })))
          .catch((e) => falhar("Permissão", e));
      },

      dropFromQueue: (id) => set((s) => ({ queue: s.queue.filter((m) => m.id !== id) })),
      dismissExit: () => set({ exited: null }),
      dismissRate: () => set({ rate: null }),

      attach: () => {
        ensureSyntaxCss();
        subscribe(tabKey, (ev) => get().onEvent(ev));
        void chatApi
          .bypassAllowed(account)
          .then((b) => set({ bypassAllowed: b }))
          .catch(() => undefined);
        return () => {
          unsubscribe(tabKey);
          // Fecha o processo da aba. Numa aba que nunca enviou nada, o backend não tem sessão
          // com esta chave e o comando é um no-op.
          void chatApi.close(tabKey).catch(() => undefined);
          // A aba sumiu: nada de pulso preso na barra de status.
          useApp.getState().setBusy(tab, false);
        };
      },
    };
  });
}
