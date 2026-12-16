/**
 * Estado do painel "Controle de código" e do painel "Execução".
 *
 * Três coisas moram aqui:
 * - os **repositórios** e o estado de cada um (`repos`), mais qual operação está em andamento em
 *   cada um (`busy`) — enquanto uma roda, os botões daquele repositório travam;
 * - as **preferências do painel**, por máquina, no `localStorage` (pastas extras, repositórios
 *   ocultos ou recolhidos, largura, último script usado, rascunho da mensagem de commit);
 * - as **execuções** de scripts do `package.json` (`runs`), alimentadas pelos eventos
 *   `run-output`/`run-exit` do backend.
 *
 * Toda operação de git passa por [`act`]: marca o repositório como ocupado, aplica o estado que
 * o comando devolve e, se falhar, mostra o motivo do git e relê o repositório (uma operação que
 * falha no meio — um pull com conflito — deixa o repositório diferente do que a tela mostra).
 */

import { create } from "zustand";
import { toast } from "sonner";
import { isTauri, listen } from "../lib/tauri";
import { fail } from "../stores/app";
import { useTerminal } from "../terminal/store";
import { gitApi, gitEvents } from "./api";
import { samePath, type Package, type RepoStatus, type RunInfo, type RunView } from "./types";

const CHAVE = "tandem.git.v1";

/** Largura do painel (px): padrão e limites do arraste. */
export const WIDTH = { min: 280, max: 640, initial: 372 };
/** Altura do painel de execução (px). */
export const DOCK = { min: 120, max: 720, initial: 260 };
/** Saída guardada por execução na interface (caracteres). */
const MAX_OUTPUT = 400_000;

/**
 * Grupo de repositórios no painel, criado pelo usuário. `repos` guarda os caminhos NA ORDEM em
 * que aparecem; um caminho que não está em nenhum grupo fica em "Sem grupo".
 */
export interface Grupo {
  id: string;
  name: string;
  collapsed: boolean;
  repos: string[];
}

interface Saved {
  /** Grupos do painel (arrastar repositório para dentro e para fora). */
  groups: Grupo[];
  /** Pastas adicionadas à mão, além dos projetos das conversas. */
  extraRoots: string[];
  /** Repositórios que o usuário tirou da lista. */
  hidden: string[];
  /** Repositórios recolhidos (só a linha de título). */
  collapsed: string[];
  /** Último script escolhido por repositório: `"<pasta do pacote>\n<script>"`. */
  lastScript: Record<string, string>;
  /** Rascunho da mensagem de commit por repositório. */
  drafts: Record<string, string>;
  width: number;
  dockHeight: number;
  graphOpen: boolean;
  /** Grafo de todas as branches (e não só da atual). */
  graphAll: boolean;
}

function ler(): Saved {
  const base: Saved = {
    groups: [],
    extraRoots: [],
    hidden: [],
    collapsed: [],
    lastScript: {},
    drafts: {},
    width: WIDTH.initial,
    dockHeight: DOCK.initial,
    graphOpen: false,
    graphAll: false,
  };
  try {
    const v = JSON.parse(localStorage.getItem(CHAVE) ?? "{}") as Partial<Saved>;
    const lista = (x: unknown) => (Array.isArray(x) ? x.filter((s): s is string => typeof s === "string") : []);
    const mapa = (x: unknown) => (x && typeof x === "object" && !Array.isArray(x) ? (x as Record<string, string>) : {});
    const num = (x: unknown, d: number, lo: number, hi: number) => (typeof x === "number" && Number.isFinite(x) ? Math.max(lo, Math.min(hi, x)) : d);
    const grupos = (x: unknown): Grupo[] =>
      Array.isArray(x)
        ? x
            .filter((g): g is Grupo => !!g && typeof g === "object" && typeof (g as Grupo).id === "string" && typeof (g as Grupo).name === "string")
            .map((g) => ({ id: g.id, name: g.name, collapsed: !!g.collapsed, repos: lista(g.repos) }))
        : [];
    return {
      groups: grupos(v.groups),
      extraRoots: lista(v.extraRoots),
      hidden: lista(v.hidden),
      collapsed: lista(v.collapsed),
      lastScript: mapa(v.lastScript),
      drafts: mapa(v.drafts),
      width: num(v.width, WIDTH.initial, WIDTH.min, WIDTH.max),
      dockHeight: num(v.dockHeight, DOCK.initial, DOCK.min, DOCK.max),
      graphOpen: !!v.graphOpen,
      graphAll: !!v.graphAll,
    };
  } catch {
    return base;
  }
}

interface GitState extends Saved {
  repos: RepoStatus[];
  loading: boolean;
  /** Já terminou a primeira leitura? (Antes disso o painel mostra esqueleto, não "vazio".) */
  loaded: boolean;
  /** Pastas da última leitura. */
  roots: string[];
  /** Operação em andamento por repositório (o rótulo aparece na linha dele). */
  busy: Record<string, string>;
  /** Pacotes (com scripts) por repositório; ausente = ainda não lido. */
  packages: Record<string, Package[]>;
  /** Repositório mostrado no grafo. */
  selected: string | null;
  /** Sobe a cada pedido de recarregar o grafo (o histórico não vem no estado do repositório). */
  graphTick: number;

  /** Repositório sendo arrastado no painel (destaca onde dá para soltar). Não é salvo. */
  arrastando: string | null;

  runs: RunView[];
  activeRun: number | null;
  dockOpen: boolean;
  /** O que o painel de baixo mostra: uma execução de script ou um terminal (`terminal/store.ts`). */
  dockView: "run" | "term";

  /** Define as pastas pesquisadas; relê só se a lista mudou. */
  setRoots: (roots: string[]) => void;
  reload: () => Promise<void>;
  refresh: (path: string) => Promise<void>;
  apply: (st: RepoStatus) => void;
  /** Roda uma operação num repositório. Devolve `true` se deu certo. */
  act: (path: string, label: string, fn: () => Promise<RepoStatus | void>) => Promise<boolean>;

  addRoot: (path: string) => void;
  removeRoot: (path: string) => void;
  setHidden: (path: string, hidden: boolean) => void;
  toggleCollapsed: (path: string) => void;
  setDraft: (path: string, text: string) => void;
  setLastScript: (repo: string, pkgDir: string, script: string) => void;
  setWidth: (px: number) => void;
  setDockHeight: (px: number) => void;
  setGraph: (p: { open?: boolean; all?: boolean; repo?: string | null }) => void;

  /** Cria um grupo vazio e devolve o id. */
  addGroup: (name: string) => string;
  renameGroup: (id: string, name: string) => void;
  /** Apaga o grupo; os repositórios dele voltam para "Sem grupo". */
  removeGroup: (id: string) => void;
  toggleGroup: (id: string) => void;
  /**
   * Põe o repositório `path` no grupo `group` (`null` = tira de qualquer grupo), antes do
   * repositório `before` se ele estiver no mesmo grupo, senão no fim.
   */
  moveToGroup: (path: string, group: string | null, before?: string | null) => void;

  loadPackages: (repo: string, force?: boolean) => Promise<void>;
  startRun: (cwd: string, script: string, manager: string) => Promise<void>;
  stopRun: (id: number) => Promise<void>;
  removeRun: (id: number) => Promise<void>;
  restartRun: (id: number) => Promise<void>;
  clearRun: (id: number) => void;
  setActiveRun: (id: number) => void;
  setDockOpen: (v: boolean) => void;
}

/** Só o que vai para o `localStorage`. */
function gravar(s: GitState): void {
  const salvo: Saved = {
    groups: s.groups,
    extraRoots: s.extraRoots,
    hidden: s.hidden,
    collapsed: s.collapsed,
    lastScript: s.lastScript,
    drafts: s.drafts,
    width: s.width,
    dockHeight: s.dockHeight,
    graphOpen: s.graphOpen,
    graphAll: s.graphAll,
  };
  try {
    localStorage.setItem(CHAVE, JSON.stringify(salvo));
  } catch {
    /* sem armazenamento: só não lembra na próxima abertura */
  }
}

/** Liga/desliga um caminho numa lista, comparando como o Windows compara. */
function alternar(lista: string[], path: string, ligar: boolean): string[] {
  const sem = lista.filter((p) => !samePath(p, path));
  return ligar ? [...sem, path] : sem;
}

/** Número da leitura em curso: uma resposta atrasada não sobrescreve a mais nova. */
let leitura = 0;

export const useGit = create<GitState>((set, get) => ({
  ...ler(),
  repos: [],
  loading: false,
  loaded: false,
  roots: [],
  busy: {},
  packages: {},
  selected: null,
  graphTick: 0,
  arrastando: null,
  runs: [],
  activeRun: null,
  dockOpen: false,
  dockView: "run",

  setRoots: (roots) => {
    const antes = get().roots;
    if (get().loaded && antes.length === roots.length && antes.every((r, i) => r === roots[i])) return;
    set({ roots });
    void get().reload();
  },

  reload: async () => {
    const n = ++leitura;
    const { roots, extraRoots } = get();
    set({ loading: true });
    try {
      const repos = await gitApi.overview([...roots, ...extraRoots]);
      if (n !== leitura) return;
      set({ repos, loaded: true });
    } catch (e) {
      if (n !== leitura) return;
      // Fora do Tauri (só o Vite no navegador) todo comando rejeita: o aviso geral do App já cobre.
      if (isTauri) fail("Repositórios", e);
      set({ loaded: true });
    } finally {
      if (n === leitura) set({ loading: false });
    }
  },

  refresh: async (path) => {
    try {
      get().apply(await gitApi.status(path));
    } catch {
      /* a pasta pode ter sumido: a próxima leitura completa tira o repositório da lista */
    }
  },

  apply: (st) => set((s) => ({ repos: s.repos.map((r) => (samePath(r.path, st.path) ? { ...st, name: r.name, worktree_of: st.worktree_of ?? r.worktree_of } : r)) })),

  act: async (path, label, fn) => {
    if (get().busy[path]) return false;
    set((s) => ({ busy: { ...s.busy, [path]: label } }));
    try {
      const st = await fn();
      if (st) get().apply(st);
      return true;
    } catch (e) {
      fail(label, e);
      void get().refresh(path);
      return false;
    } finally {
      set((s) => {
        const { [path]: _, ...resto } = s.busy;
        return { busy: resto };
      });
    }
  },

  addRoot: (path) => {
    set((s) => ({ extraRoots: alternar(s.extraRoots, path, true) }));
    gravar(get());
    void get().reload();
  },
  removeRoot: (path) => {
    set((s) => ({ extraRoots: alternar(s.extraRoots, path, false) }));
    gravar(get());
    void get().reload();
  },
  setHidden: (path, hidden) => {
    set((s) => ({ hidden: alternar(s.hidden, path, hidden) }));
    gravar(get());
  },
  toggleCollapsed: (path) => {
    set((s) => ({ collapsed: alternar(s.collapsed, path, !s.collapsed.some((p) => samePath(p, path))) }));
    gravar(get());
  },
  setDraft: (path, text) => {
    set((s) => {
      const drafts = { ...s.drafts };
      if (text) drafts[path] = text;
      else delete drafts[path];
      return { drafts };
    });
    gravar(get());
  },
  setLastScript: (repo, pkgDir, script) => {
    set((s) => ({ lastScript: { ...s.lastScript, [repo]: `${pkgDir}\n${script}` } }));
    gravar(get());
  },
  setWidth: (px) => {
    set({ width: Math.round(Math.max(WIDTH.min, Math.min(WIDTH.max, px))) });
    gravar(get());
  },
  setDockHeight: (px) => {
    set({ dockHeight: Math.round(Math.max(DOCK.min, Math.min(DOCK.max, px))) });
    gravar(get());
  },
  setGraph: (p) => {
    set((s) => ({ graphOpen: p.open ?? s.graphOpen, graphAll: p.all ?? s.graphAll, selected: p.repo === undefined ? s.selected : p.repo }));
    gravar(get());
  },

  addGroup: (name) => {
    const id = `g${Date.now().toString(36)}${Math.random().toString(36).slice(2, 6)}`;
    set((s) => ({ groups: [...s.groups, { id, name: name.trim() || "Novo grupo", collapsed: false, repos: [] }] }));
    gravar(get());
    return id;
  },
  renameGroup: (id, name) => {
    const nome = name.trim();
    if (!nome) return;
    set((s) => ({ groups: s.groups.map((g) => (g.id === id ? { ...g, name: nome } : g)) }));
    gravar(get());
  },
  removeGroup: (id) => {
    set((s) => ({ groups: s.groups.filter((g) => g.id !== id) }));
    gravar(get());
  },
  toggleGroup: (id) => {
    set((s) => ({ groups: s.groups.map((g) => (g.id === id ? { ...g, collapsed: !g.collapsed } : g)) }));
    gravar(get());
  },
  moveToGroup: (path, group, before) => {
    set((s) => ({
      groups: s.groups.map((g) => {
        const sem = g.repos.filter((p) => !samePath(p, path));
        if (g.id !== group) return sem.length === g.repos.length ? g : { ...g, repos: sem };
        const i = before ? sem.findIndex((p) => samePath(p, before)) : -1;
        const repos = i < 0 ? [...sem, path] : [...sem.slice(0, i), path, ...sem.slice(i)];
        // Soltar o grupo recolhido abre ele: o usuário quer ver onde o repositório foi parar.
        return { ...g, repos, collapsed: false };
      }),
    }));
    gravar(get());
  },

  loadPackages: async (repo, force) => {
    if (!force && get().packages[repo]) return;
    try {
      const pkgs = await gitApi.packages(repo);
      set((s) => ({ packages: { ...s.packages, [repo]: pkgs } }));
    } catch {
      set((s) => ({ packages: { ...s.packages, [repo]: [] } }));
    }
  },

  startRun: async (cwd, script, manager) => {
    try {
      const info = await gitApi.runStart(cwd, script, manager);
      set((s) => ({ runs: [...s.runs.filter((r) => r.id !== info.id), { ...info, output: "" }], activeRun: info.id, dockOpen: true, dockView: "run" }));
    } catch (e) {
      fail(`${manager} run ${script}`, e);
    }
  },
  stopRun: async (id) => {
    try {
      await gitApi.runStop(id);
    } catch (e) {
      fail("Parar execução", e);
    }
  },
  removeRun: async (id) => {
    try {
      await gitApi.runRemove(id);
    } catch {
      /* já não existia no backend: tira da tela do mesmo jeito */
    }
    pendente.delete(id);
    set((s) => {
      const runs = s.runs.filter((r) => r.id !== id);
      const activeRun = s.activeRun === id ? (runs[runs.length - 1]?.id ?? null) : s.activeRun;
      // O painel continua aberto se ainda há o que mostrar nele (outra execução ou um terminal).
      const sobra = runs.length > 0 || useTerminal.getState().terms.length > 0;
      return { runs, activeRun, dockOpen: s.dockOpen && sobra, dockView: runs.length > 0 ? s.dockView : "term" };
    });
  },
  restartRun: async (id) => {
    const r = get().runs.find((x) => x.id === id);
    if (!r) return;
    const manager = r.command.split(" ")[0] ?? "npm";
    await get().removeRun(id);
    await get().startRun(r.cwd, r.script, manager);
  },
  clearRun: (id) => set((s) => ({ runs: s.runs.map((r) => (r.id === id ? { ...r, output: "" } : r)) })),
  setActiveRun: (id) => set({ activeRun: id, dockOpen: true, dockView: "run" }),
  setDockOpen: (v) => set({ dockOpen: v }),
}));

/* ---------------------------------------------------------------------------------------------
   Eventos do executor
   ---------------------------------------------------------------------------------------------
   Um servidor de desenvolvimento subindo escreve dezenas de pedaços por segundo. Cada pedaço
   virando um `set` re-renderizaria o painel a cada um: os pedaços são acumulados e aplicados
   uma vez por quadro. */

const pendente = new Map<number, string>();
let agendado = false;

function despejar(): void {
  agendado = false;
  if (pendente.size === 0) return;
  const lote = new Map(pendente);
  pendente.clear();
  useGit.setState((s) => ({
    runs: s.runs.map((r) => {
      const mais = lote.get(r.id);
      if (!mais) return r;
      let output = r.output + mais;
      if (output.length > MAX_OUTPUT) {
        const de = output.length - Math.floor(MAX_OUTPUT * 0.75);
        const quebra = output.indexOf("\n", de);
        output = output.slice(quebra >= 0 ? quebra + 1 : de);
      }
      return { ...r, output };
    }),
  }));
}

let ligado = false;

/** Liga os ouvintes de `run-output`/`run-exit` e recupera as execuções vivas. Idempotente. */
export function iniciarExecucoes(): void {
  if (ligado || !isTauri) return;
  ligado = true;
  void listen<{ id: number; data: string }>(gitEvents.RUN_OUTPUT, (p) => {
    pendente.set(p.id, (pendente.get(p.id) ?? "") + p.data);
    if (!agendado) {
      agendado = true;
      requestAnimationFrame(despejar);
    }
  });
  void listen<RunInfo>(gitEvents.RUN_EXIT, (info) => {
    despejar();
    useGit.setState((s) => ({ runs: s.runs.map((r) => (r.id === info.id ? { ...r, ...info } : r)) }));
    if (!info.stopped && info.code !== 0) {
      toast.error(`${info.package}: ${info.command} terminou com erro`, { description: info.code == null ? "processo encerrado" : `código de saída ${info.code}` });
    }
  });
  // Depois de um recarregamento da página (Vite, F5), os processos continuam vivos no backend.
  void gitApi
    .runList()
    .then((runs) => {
      if (runs.length === 0) return;
      useGit.setState((s) => ({ runs, activeRun: s.activeRun ?? runs[runs.length - 1]!.id }));
    })
    .catch(() => undefined);
}

/** Execução viva deste script nesta pasta, se houver. */
export function runningOf(runs: RunView[], cwd: string, script: string): RunView | undefined {
  return runs.find((r) => r.running && r.script === script && samePath(r.cwd, cwd));
}
