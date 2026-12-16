/**
 * Estado global do app — porte de `AppCtx` em `ui-leptos/src/app.rs`.
 *
 * Contas, configuração, árvore da barra lateral, abas e quais abas estão "gerando". Fora disso,
 * cada tela guarda o próprio estado local.
 *
 * Avisos (toast) são do `sonner`: `toast.success(...)` / `toast.error(...)` direto no componente.
 * Para erro vindo de comando, use [`fail`], que já normaliza a mensagem.
 */

import { create } from "zustand";
import { toast } from "sonner";
import { api, errMsg, windowApi } from "../lib/tauri";
import { sameTab, type AccountTree, type AccountView, type ConfigView, type Tab, type TabKind } from "../lib/types";

/** Mostra um erro de comando com um prefixo de contexto. */
export function fail(contexto: string, e: unknown): void {
  toast.error(contexto, { description: errMsg(e) });
}

interface AppState {
  accounts: AccountView[];
  config: ConfigView | null;
  /** Árvore da barra lateral (todas as contas). */
  tree: AccountTree[];
  treeLoading: boolean;
  /** Já terminou a primeira carga? (Antes disso a barra lateral mostra esqueleto, não "vazio".) */
  treeLoaded: boolean;

  tabs: Tab[];
  active: number | null;
  /**
   * Abas que estão gerando resposta. A barra de título mostra o pulso na aba.
   *
   * **Contrato para o agente do chat:** chame `setBusy(tab, true)` ao enviar a mensagem e
   * `setBusy(tab, false)` quando o `result` chegar (ou der erro). O id da aba é a prop `tab`
   * que a visão de chat recebe.
   */
  busy: Set<number>;

  reloadAccounts: () => Promise<void>;
  reloadTree: () => Promise<void>;
  /** Abre (ou foca, se já aberta) uma aba. Devolve o id. */
  open: (kind: TabKind) => number;
  close: (id: number) => void;
  /** Muda a aba `id` de lugar na faixa (arrastar). `to` é a posição final. */
  move: (id: number, to: number) => void;
  /**
   * Leva a aba `id` para uma janela nova, aberta em `x`/`y` da tela (aba solta fora da faixa).
   * A conversa fecha aqui e reabre lá retomando a mesma sessão; por isso uma conversa que está
   * respondendo não sai (fechá-la cortaria a resposta).
   */
  tearOut: (id: number, x: number, y: number) => Promise<void>;
  setActive: (id: number) => void;
  /** Troca o conteúdo de uma aba (ex.: o chat ganhou `session` depois da 1ª mensagem). */
  retitle: (id: number, kind: TabKind) => void;
  setBusy: (id: number, v: boolean) => void;

  // ---- derivados ----
  account: (id: string) => AccountView | undefined;
  /** Cor da conta (cinza se não achar). Vai para `--acc`. */
  colorOf: (id: string) => string;
  /** Conta da aba ativa (para a barra de status). */
  activeAccount: () => string | null;
  /**
   * Onde uma "nova conversa" sem contexto abriria: o projeto da aba ativa (chat ou mapa de
   * agentes), senão o da última aba de chat, senão o projeto mais recente da conta padrão.
   * `null` quando ainda não há projeto nenhum. Use com `useShallow` (devolve objeto novo).
   */
  newChatTarget: () => { account: string; project: string } | null;
  /** Abre uma conversa nova em `newChatTarget()` (botão "+" e Ctrl+T). */
  newChat: () => void;
}

/* ---------------------------------------------------------------------------------------------
   Abas lembradas entre aberturas do app
   ---------------------------------------------------------------------------------------------
   Fechar e abrir o app (ou o Vite recarregar a página em desenvolvimento) zerava as abas. Agora a
   lista volta como estava. Só entra o que dá para reabrir sem estado: conversa que já tem
   `.jsonl`, Consumo, Contas, sub-agente e mapa de agentes. "Nova conversa" sem sessão fica de
   fora — reabri-la seria uma aba vazia. Reabrir não inicia o `claude.exe`: o chat só sobe o
   processo no primeiro envio. É conveniência: se o armazenamento falhar, abre sem abas. */

const CHAVE_ABAS = "tandem.tabs.v1";

/**
 * Janela aberta ao arrastar uma aba para fora (`window_open_tab` no backend): o script de
 * inicialização dela deixa aqui a aba com que ela nasce.
 */
const janelaExtra = (window as { __TANDEM_JANELA__?: { tab: TabKind } }).__TANDEM_JANELA__ ?? null;
/** Esta é uma janela extra (e não a principal)? */
export const ehJanelaExtra = janelaExtra != null;

/**
 * Onde as abas ficam lembradas. A principal usa o `localStorage` (vale para a próxima abertura
 * do app). Uma janela extra usa o `sessionStorage`, que é só dela: assim ela não sobrescreve as
 * abas da principal, e um F5 nela volta com as abas DELA.
 */
function armazem(): Storage {
  return ehJanelaExtra ? sessionStorage : localStorage;
}

function abasSalvas(): { tabs: Tab[]; active: number | null } {
  try {
    const salvo = armazem().getItem(CHAVE_ABAS);
    if (!salvo && janelaExtra) return { tabs: [{ id: 1, kind: janelaExtra.tab }], active: 1 };
    const v = JSON.parse(salvo ?? "null") as { kinds?: TabKind[]; active?: number } | null;
    const kinds = Array.isArray(v?.kinds) ? v.kinds.filter((k) => k && typeof k.kind === "string") : [];
    const tabs = kinds.map((kind, i) => ({ id: i + 1, kind }));
    const active = typeof v?.active === "number" && tabs[v.active] ? tabs[v.active]!.id : (tabs[tabs.length - 1]?.id ?? null);
    return { tabs, active };
  } catch {
    return { tabs: [], active: null };
  }
}

function guardarAbas(tabs: Tab[], active: number | null): void {
  try {
    const lembraveis = tabs.filter((t) => t.kind.kind !== "chat" || !!t.kind.target.session);
    const i = lembraveis.findIndex((t) => t.id === active);
    armazem().setItem(CHAVE_ABAS, JSON.stringify({ kinds: lembraveis.map((t) => t.kind), active: i }));
  } catch {
    /* sem armazenamento: só não lembra */
  }
}

const inicio = abasSalvas();
let nextId = inicio.tabs.length + 1;

export const useApp = create<AppState>((set, get) => ({
  accounts: [],
  config: null,
  tree: [],
  treeLoading: false,
  treeLoaded: false,
  tabs: inicio.tabs,
  active: inicio.active,
  busy: new Set(),

  reloadAccounts: async () => {
    try {
      set({ accounts: await api.listAccounts() });
    } catch (e) {
      fail("Contas", e);
    }
    try {
      set({ config: await api.getConfig() });
    } catch {
      /* `get_config` falhando não impede usar o app; a faixa de primeira execução cobre isso. */
    }
  },

  reloadTree: async () => {
    if (get().treeLoading) return;
    set({ treeLoading: true });
    try {
      set({ tree: await api.listProjects(), treeLoaded: true });
    } catch (e) {
      fail("Conversas", e);
      set({ treeLoaded: true });
    } finally {
      set({ treeLoading: false });
    }
  },

  open: (kind) => {
    const existente = get().tabs.find((t) => sameTab(t.kind, kind));
    if (existente) {
      get().retitle(existente.id, kind);
      set({ active: existente.id });
      return existente.id;
    }
    const id = nextId++;
    set((s) => ({ tabs: [...s.tabs, { id, kind }], active: id }));
    return id;
  },

  close: (id) => {
    const { tabs, active, busy } = get();
    const i = tabs.findIndex((t) => t.id === id);
    if (i < 0) return;
    const restantes = tabs.filter((t) => t.id !== id);
    const proximo = restantes[i] ?? restantes[restantes.length - 1] ?? null;
    const b = new Set(busy);
    b.delete(id);
    set({ tabs: restantes, busy: b, active: active === id ? (proximo ? proximo.id : null) : active });
  },

  move: (id, to) =>
    set((s) => {
      const i = s.tabs.findIndex((t) => t.id === id);
      const destino = Math.max(0, Math.min(to, s.tabs.length - 1));
      if (i < 0 || i === destino) return s;
      const tabs = s.tabs.slice();
      const [aba] = tabs.splice(i, 1);
      tabs.splice(destino, 0, aba!);
      return { tabs };
    }),

  tearOut: async (id, x, y) => {
    const aba = get().tabs.find((t) => t.id === id);
    if (!aba) return;
    if (get().busy.has(id)) {
      toast.error("Esta conversa está respondendo", { description: "Espere a resposta terminar para levá-la para outra janela." });
      return;
    }
    try {
      await api.openTabWindow(aba.kind, x, y, window.innerWidth, window.innerHeight);
      get().close(id);
    } catch (e) {
      fail("Abrir em outra janela", e);
    }
  },

  setActive: (id) => set({ active: id }),

  /**
   * Atualiza a conversa de uma aba de chat (título e, numa conversa nova, a própria sessão).
   *
   * Dois casos, e os dois importam:
   * 1. a aba já aponta para uma conversa e o CLI gerou um título melhor — só troca o texto;
   * 2. a aba foi aberta como "Nova conversa" (`session: null`) e o CLI acabou de criar o
   *    `.jsonl`: aí a aba PASSA A APONTAR para essa conversa. Sem isso ela ficaria "Nova
   *    conversa" para sempre e abrir a mesma conversa pela barra lateral criaria uma 2ª aba,
   *    porque `sameSession` compara o id da sessão.
   *
   * Em qualquer caso, só mexemos quando algo mudou de verdade, para não re-renderizar à toa.
   */
  retitle: (id, kind) => {
    if (kind.kind !== "chat" || !kind.target.session) return;
    const nova = kind.target.session;
    set((s) => ({
      tabs: s.tabs.map((t) => {
        if (t.id !== id || t.kind.kind !== "chat") return t;
        const atual = t.kind.target.session;
        if (atual && atual.id === nova.id && atual.path === nova.path && atual.title === nova.title) return t;
        return { ...t, kind: { kind: "chat", target: { ...t.kind.target, session: nova } } };
      }),
    }));
  },

  setBusy: (id, v) =>
    set((s) => {
      if (s.busy.has(id) === v) return s;
      const b = new Set(s.busy);
      if (v) b.add(id);
      else b.delete(id);
      return { busy: b };
    }),

  account: (id) => get().accounts.find((a) => a.id === id),
  colorOf: (id) => get().accounts.find((a) => a.id === id)?.color ?? "#94a3b8",

  newChatTarget: () => {
    const { active, tabs, tree, config } = get();
    const daAba = (t: Tab | undefined) =>
      t && (t.kind.kind === "chat" || t.kind.kind === "agents") ? { account: t.kind.target.account, project: t.kind.target.project } : null;
    const ativa = daAba(tabs.find((t) => t.id === active));
    if (ativa) return ativa;
    const ultima = daAba([...tabs].reverse().find((t) => t.kind.kind === "chat"));
    if (ultima) return ultima;
    const conta = tree.find((a) => a.account === config?.default_account) ?? tree[0];
    const p = conta?.projects[0];
    return conta && p ? { account: conta.account, project: p.path } : null;
  },

  newChat: () => {
    const alvo = get().newChatTarget();
    if (alvo) get().open({ kind: "chat", target: { ...alvo, session: null } });
  },

  activeAccount: () => {
    const { active, tabs } = get();
    if (active == null) return null;
    const t = tabs.find((x) => x.id === active);
    return t?.kind.kind === "chat" || t?.kind.kind === "agents" ? t.kind.target.account : null;
  },
}));

// Grava a cada mudança de abas ou de aba ativa (só nessas: o resto do estado muda muito mais).
useApp.subscribe((s, antes) => {
  if (s.tabs !== antes.tabs || s.active !== antes.active) guardarAbas(s.tabs, s.active);
  // Janela extra sem abas não tem razão de existir (como a janela de um navegador).
  if (ehJanelaExtra && antes.tabs.length > 0 && s.tabs.length === 0) void windowApi.close();
});

/** Título e cor de uma aba. Cor `null` = aba que não é de conversa. */
export function tabLabel(kind: TabKind, colorOf: (id: string) => string): { title: string; color: string | null } {
  switch (kind.kind) {
    case "chat": {
      const projeto = kind.target.project.split(/[\\/]/).filter(Boolean).pop() ?? kind.target.project;
      return {
        title: kind.target.session ? kind.target.session.title : `Nova conversa · ${projeto}`,
        color: colorOf(kind.target.account),
      };
    }
    case "usage":
      return { title: "Consumo", color: null };
    case "accounts":
      return { title: "Contas", color: null };
    case "subagent":
      return { title: kind.ref.label, color: null };
    case "agents":
      return {
        title: kind.target.session?.title ? `Agentes · ${kind.target.session.title}` : "Agentes",
        color: colorOf(kind.target.account),
      };
    case "env": {
      // Nome do arquivo + repositório: dois `.env` de projetos diferentes não podem se confundir.
      const repo = kind.repo.split(/[\\/]/).filter(Boolean).pop() ?? kind.repo;
      return { title: `${kind.path.split("/").pop()} · ${repo}`, color: null };
    }
    case "file":
      return { title: kind.name, color: null };
  }
}
