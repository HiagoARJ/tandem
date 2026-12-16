/**
 * Terminais integrados do painel de baixo (backend: `src-tauri/src/commands/terminal.rs`).
 *
 * Cada terminal é um shell de verdade num pseudoterminal; aqui ficam a lista (`terms`), qual
 * está à vista e o shell padrão (por máquina, no `localStorage`).
 *
 * As instâncias do xterm.js moram FORA do React, num mapa por `id`: são criadas quando o
 * terminal abre e vivem até ele ser fechado. O componente ([`TerminalPane`]) só pendura o
 * elemento delas na tela. Assim recolher o painel ou trocar de aba não perde o histórico, e a
 * saída que chega com o painel fechado não se perde.
 */

import { FitAddon } from "@xterm/addon-fit";
import { WebLinksAddon } from "@xterm/addon-web-links";
import { Terminal, type ITheme } from "@xterm/xterm";
import { create } from "zustand";
import { toast } from "sonner";
import { api, errMsg, invoke, isTauri, listen } from "../lib/tauri";
import { useGit } from "../git/store";
import { useApp } from "../stores/app";
import { useTheme } from "../stores/theme";

export interface Shell {
  id: string;
  label: string;
  path: string;
}

export interface TermInfo {
  id: number;
  shell: string;
  label: string;
  cwd: string;
  started: number;
  running: boolean;
  code: number | null;
}

const termApi = {
  shells: () => invoke<Shell[]>("term_shells"),
  open: (shell: string, cwd: string | null, cols: number, rows: number) => invoke<TermInfo>("term_open", { shell, cwd, cols, rows }),
  openRemote: (account: string, cwd: string, session_id: string, name: string, cols: number, rows: number) =>
    invoke<TermInfo>("term_open_remote", { account, cwd, session_id, name, cols, rows }),
  write: (id: number, data: string) => invoke<void>("term_write", { id, data }),
  resize: (id: number, cols: number, rows: number) => invoke<void>("term_resize", { id, cols, rows }),
  close: (id: number) => invoke<void>("term_close", { id }),
  list: () => invoke<(TermInfo & { output: string })[]>("term_list"),
};

const CHAVE = "tandem.terminal.v1";

function shellSalvo(): string | null {
  try {
    return localStorage.getItem(CHAVE);
  } catch {
    return null;
  }
}

/* =============================================================================================
   Instâncias do xterm.js
   ============================================================================================= */

interface Instancia {
  term: Terminal;
  fit: FitAddon;
  /** Elemento onde o xterm desenha; o componente o move para dentro do painel. */
  host: HTMLDivElement;
  /** Último tamanho mandado ao backend (para não repetir a cada `fit`). */
  tamanho: string;
}

const instancias = new Map<number, Instancia>();

/**
 * Cor de um token do tema (`--ok-text`) num formato que o xterm entende. Os tokens podem ser
 * `color-mix()`, que ele não lê: o navegador pinta um pixel e a cor sai dele.
 */
function cor(token: string, alfa = 1): string {
  const v = getComputedStyle(document.documentElement).getPropertyValue(token).trim();
  const ctx = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
  if (!v || !ctx) return "#888888";
  ctx.fillStyle = v;
  ctx.fillRect(0, 0, 1, 1);
  const [r, g, b] = ctx.getImageData(0, 0, 1, 1).data;
  return `rgba(${r}, ${g}, ${b}, ${alfa})`;
}

/** As 16 cores ANSI nos tokens do tema, como o painel de execução (`git/ansi.ts`) faz. */
function temaXterm(): ITheme {
  const base = ["--text-3", "--danger-text", "--ok-text", "--warn-text", "--info-text", "--accent-2-text", "--accent-3-text", "--text-1"].map((t) => cor(t));
  const [black, red, green, yellow, blue, magenta, cyan, white] = base as [string, string, string, string, string, string, string, string];
  return {
    // Transparente: o painel é vidro, e o terminal fica sobre ele como o resto da janela.
    background: "rgba(0, 0, 0, 0)",
    foreground: cor("--text-1"),
    cursor: cor("--accent-text"),
    cursorAccent: cor("--surface-2"),
    selectionBackground: cor("--accent-text", 0.3),
    black,
    red,
    green,
    yellow,
    blue,
    magenta,
    cyan,
    white,
    brightBlack: cor("--text-2"),
    brightRed: red,
    brightGreen: green,
    brightYellow: yellow,
    brightBlue: blue,
    brightMagenta: magenta,
    brightCyan: cyan,
    brightWhite: white,
  };
}

/** `inicial`: saída já acumulada no backend (recuperação depois de recarregar a página). */
function criarInstancia(id: number, inicial = ""): Instancia {
  const term = new Terminal({
    allowTransparency: true,
    theme: temaXterm(),
    fontFamily: getComputedStyle(document.documentElement).getPropertyValue("--font-mono").trim() || "Consolas, monospace",
    fontSize: 13,
    lineHeight: 1.2,
    cursorBlink: true,
    scrollback: 5000,
    // O ConPTY reflui as linhas do jeito dele ao redimensionar; o xterm precisa saber disso.
    ...(navigator.userAgent.includes("Windows") ? { windowsPty: { backend: "conpty" as const } } : {}),
  });
  const fit = new FitAddon();
  term.loadAddon(fit);
  term.loadAddon(new WebLinksAddon((_e, url) => void api.openUrl(url).catch((err) => toast.error(errMsg(err)))));

  /*
   * Teclas que o app trata, e não o shell:
   * - Ctrl+J recolhe o painel (é o atalho global; deixa o evento subir até a janela);
   * - Ctrl+C com texto selecionado copia, como no Windows Terminal. Sem seleção, é o ^C de sempre;
   * - Ctrl+V e Ctrl+Shift+V colam: o xterm não trata a tecla, e o navegador dispara o `paste`
   *   que ele ouve (sem isso iria um ^V para o shell).
   */
  term.attachCustomKeyEventHandler((e) => {
    if (e.type !== "keydown" || !e.ctrlKey || e.altKey) return true;
    const k = e.key.toLowerCase();
    if (k === "j" && !e.shiftKey) return false;
    if (k === "c" && term.hasSelection()) {
      void navigator.clipboard.writeText(term.getSelection());
      term.clearSelection();
      e.preventDefault();
      return false;
    }
    if (k === "c" && e.shiftKey) return false;
    if (k === "v") return false;
    return true;
  });

  term.onData((data) => void termApi.write(id, data).catch(() => undefined));
  term.onResize(({ cols, rows }) => {
    const inst = instancias.get(id);
    const t = `${cols}x${rows}`;
    if (!inst || inst.tamanho === t) return;
    inst.tamanho = t;
    void termApi.resize(id, cols, rows).catch(() => undefined);
  });

  const host = document.createElement("div");
  host.className = "h-full w-full";
  const inst: Instancia = { term, fit, host, tamanho: "" };
  instancias.set(id, inst);
  // Na ordem em que chegou: o acumulado no backend, depois o que veio por evento enquanto isso.
  const depois = semDono.get(id) ?? "";
  semDono.delete(id);
  if (inicial || depois) term.write(inicial + depois);
  return inst;
}

/**
 * Saída que chegou antes de a instância existir. O shell sobe e escreve enquanto o `term_open`
 * ainda está voltando; entre essas primeiras linhas vem o `ESC[6n` do ConPTY, que pergunta onde
 * está o cursor e segura TODO o resto até o xterm responder. Perder esse pedaço deixava o
 * terminal em branco.
 */
const semDono = new Map<number, string>();

/** A instância do terminal `id` (o painel pendura o `host` dela na tela). */
export function instanciaDe(id: number): Instancia | undefined {
  return instancias.get(id);
}

/** Ajusta o terminal ao tamanho do painel. `open` do xterm só pode rodar com o elemento na tela. */
export function encaixar(id: number): void {
  const inst = instancias.get(id);
  if (!inst || !inst.host.isConnected || inst.host.clientWidth === 0) return;
  if (!inst.term.element) inst.term.open(inst.host);
  try {
    inst.fit.fit();
  } catch {
    /* painel sem tamanho ainda */
  }
}

/**
 * Pasta onde um terminal novo abre: o projeto da aba em foco (conversa, mapa de agentes, `.env`),
 * senão o repositório escolhido no painel de git. `null` = pasta do usuário.
 */
export function pastaDoFoco(): string | null {
  const { tabs, active } = useApp.getState();
  const k = tabs.find((t) => t.id === active)?.kind;
  if (k?.kind === "chat" || k?.kind === "agents") return k.target.project;
  if (k?.kind === "env") return k.repo;
  const g = useGit.getState();
  return g.selected ?? g.repos[0]?.path ?? null;
}

function descartar(id: number): void {
  instancias.get(id)?.term.dispose();
  instancias.delete(id);
}

// Trocar de tema repinta os terminais abertos.
useTheme.subscribe((s, antes) => {
  if (s.theme === antes.theme && s.mode === antes.mode) return;
  // Um quadro depois: os atributos do `<html>` mudam junto com a loja, e os tokens só valem depois.
  requestAnimationFrame(() => {
    const tema = temaXterm();
    for (const i of instancias.values()) i.term.options.theme = tema;
  });
});

/* =============================================================================================
   Loja
   ============================================================================================= */

interface TermState {
  shells: Shell[];
  /** Shell do botão "+" (o último escolhido no menu). */
  shellPadrao: string | null;
  terms: TermInfo[];
  active: number | null;

  loadShells: () => Promise<void>;
  /** Abre um terminal novo e o põe à vista. `shell` ausente = o padrão; `cwd` ausente = [`pastaDoFoco`]. */
  open: (shell?: string, cwd?: string | null) => Promise<void>;
  /**
   * Controle remoto: abre a conversa `sessionId` no Claude Code interativo, num terminal, com o
   * Remote Control ligado. O link para o claude.ai/celular aparece no terminal.
   */
  openRemote: (p: { account: string; cwd: string; sessionId: string; name: string }) => Promise<boolean>;
  close: (id: number) => Promise<void>;
  setActive: (id: number) => void;
}

export const useTerminal = create<TermState>((set, get) => ({
  shells: [],
  shellPadrao: shellSalvo(),
  terms: [],
  active: null,

  loadShells: async () => {
    if (get().shells.length) return;
    try {
      set({ shells: await termApi.shells() });
    } catch {
      /* fora do Tauri */
    }
  },

  open: async (shell, cwd) => {
    await get().loadShells();
    const { shells, shellPadrao } = get();
    const escolhido = shell ?? (shells.some((s) => s.id === shellPadrao) ? shellPadrao : shells[0]?.id);
    if (!escolhido) {
      toast.error("Nenhum shell encontrado nesta máquina.");
      return;
    }
    if (shell) {
      set({ shellPadrao: shell });
      try {
        localStorage.setItem(CHAVE, shell);
      } catch {
        /* só não lembra na próxima abertura */
      }
    }
    try {
      // Tamanho provisório: o painel corrige com o `fit` assim que o terminal aparecer.
      const info = await termApi.open(escolhido, cwd === undefined ? pastaDoFoco() : cwd, 120, 30);
      criarInstancia(info.id);
      set((s) => ({ terms: [...s.terms, info], active: info.id }));
      useGit.setState({ dockOpen: true, dockView: "term" });
    } catch (e) {
      toast.error("Abrir o terminal", { description: errMsg(e) });
    }
  },

  openRemote: async ({ account, cwd, sessionId, name }) => {
    try {
      const info = await termApi.openRemote(account, cwd, sessionId, name, 120, 30);
      criarInstancia(info.id);
      set((s) => ({ terms: [...s.terms, info], active: info.id }));
      useGit.setState({ dockOpen: true, dockView: "term" });
      return true;
    } catch (e) {
      toast.error("Controle remoto", { description: errMsg(e) });
      return false;
    }
  },

  close: async (id) => {
    // Sai da tela na hora; matar a árvore (`taskkill /T`) leva um segundo e corre por trás.
    void termApi.close(id).catch(() => undefined);
    descartar(id);
    set((s) => {
      const terms = s.terms.filter((t) => t.id !== id);
      const active = s.active === id ? (terms[terms.length - 1]?.id ?? null) : s.active;
      return { terms, active };
    });
    const g = useGit.getState();
    if (get().terms.length === 0) useGit.setState({ dockView: "run", dockOpen: g.dockOpen && g.runs.length > 0 });
  },

  setActive: (id) => {
    set({ active: id });
    useGit.setState({ dockOpen: true, dockView: "term" });
  },
}));

/* ---------------------------------------------------------------------------------------------
   Eventos
   --------------------------------------------------------------------------------------------- */

let ligado = false;

/** Liga os ouvintes de `term-output`/`term-exit` e recupera os terminais vivos. Idempotente. */
export function iniciarTerminais(): void {
  if (ligado || !isTauri) return;
  ligado = true;
  void listen<{ id: number; data: string }>("term-output", (p) => {
    const inst = instancias.get(p.id);
    if (inst) inst.term.write(p.data);
    else semDono.set(p.id, (semDono.get(p.id) ?? "") + p.data);
  });
  void listen<TermInfo>("term-exit", (info) => {
    useTerminal.setState((s) => ({ terms: s.terms.map((t) => (t.id === info.id ? info : t)) }));
    instancias.get(info.id)?.term.write(`\r\n\x1b[2m[processo encerrado${info.code ? ` com código ${info.code}` : ""}]\x1b[0m\r\n`);
  });
  // Depois de um recarregamento da página (Vite, F5), os shells continuam vivos no backend.
  void termApi
    .list()
    .then((lista) => {
      if (lista.length === 0) return;
      for (const t of lista) {
        if (!instancias.has(t.id)) criarInstancia(t.id, t.output);
      }
      const terms = lista.map(({ output: _, ...info }) => info);
      useTerminal.setState((s) => ({ terms, active: s.active ?? terms[terms.length - 1]!.id }));
    })
    .catch(() => undefined);
}
