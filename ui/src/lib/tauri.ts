/**
 * Ponte com o backend: `invoke`, `listen`, diálogos nativos e controle da janela.
 *
 * É o equivalente do antigo `ui-leptos/src/api.rs`. Três regras:
 *
 * 1. **Argumentos em `snake_case`.** Os comandos declaram `rename_all = "snake_case"`, então
 *    `invoke("pin_session", { account, session, pinned })` — e não `sessionId`.
 * 2. **Erro é string.** O Rust serializa `CmdError` como texto; [`errMsg`] normaliza qualquer
 *    coisa que o `catch` receba numa mensagem legível.
 * 3. **Fora do Tauri nada funciona.** Abrir `http://localhost:1420` no navegador serve para ver
 *    o layout, mas todo comando rejeita. [`isTauri`] diz em qual dos dois a gente está, e o
 *    `App` mostra um aviso.
 *
 * `@tauri-apps/api` é importado de forma **preguiçosa** (`await import`) para o pacote do
 * navegador não quebrar quando o módulo não acha o IPC.
 */

import type {
  AccountTree,
  AccountView,
  AddAccountResult,
  ConfigView,
  CopyPlanView,
  PickedFolder,
  SubagentInfo,
  TabKind,
  Transcript,
  UiPrefsView,
} from "./types";

/** Estamos dentro do app Tauri? (`__TAURI_INTERNALS__` só existe no WebView do Tauri.) */
export const isTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

/** Normaliza o que o `catch` de um `invoke` recebe numa mensagem. */
export function errMsg(e: unknown): string {
  if (typeof e === "string") return e;
  if (e instanceof Error) return e.message;
  if (e && typeof e === "object" && "message" in e) return String((e as { message: unknown }).message);
  try {
    return JSON.stringify(e);
  } catch {
    return String(e);
  }
}

/** Chamada genérica. Use os atalhos de [`api`] quando existirem. */
export async function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  if (!isTauri) throw new Error("fora do app Tauri: comandos indisponíveis");
  const core = await import("@tauri-apps/api/core");
  try {
    return await core.invoke<T>(cmd, args);
  } catch (e) {
    throw new Error(errMsg(e));
  }
}

export type Unlisten = () => void;

/**
 * Ouve um evento do backend. Devolve a função de cancelar — **sempre** chame no `cleanup` do
 * `useEffect`, senão o ouvinte sobrevive ao componente (e com o StrictMode do React 19, que
 * monta duas vezes em desenvolvimento, você recebe tudo em dobro).
 *
 *     useEffect(() => {
 *       const p = listen<SessionsChanged>(events.SESSIONS_CHANGED, (e) => { ... });
 *       return () => void p.then((un) => un());
 *     }, []);
 */
export async function listen<T>(name: string, cb: (payload: T) => void): Promise<Unlisten> {
  if (!isTauri) return () => undefined;
  const { listen: tauriListen } = await import("@tauri-apps/api/event");
  return tauriListen<T>(name, (e) => cb(e.payload));
}

/** Nomes dos eventos que o backend emite (`src-tauri/src/state.rs`). */
export const events = {
  /** Arquivos em `<conta>/projects` mudaram. Payload: `SessionsChanged`. */
  SESSIONS_CHANGED: "sessions-changed",
  /** Conta/regra/override mudou. Payload: `null`. Trocar de TEMA **não** emite isto. */
  CONFIG_CHANGED: "config-changed",
  /** Fim do login de uma conta. Payload: `LoginFinished`. */
  LOGIN_FINISHED: "account-login-finished",
  /** Andamento de uma cópia entre contas. Payload: `MigrateProgress`. */
  MIGRATE_PROGRESS: "migrate-progress",
} as const;

/* =============================================================================================
   Comandos
   ============================================================================================= */

export const api = {
  // ---- contas ----
  listAccounts: () => invoke<AccountView[]>("list_accounts"),
  getConfig: () => invoke<ConfigView>("get_config"),
  addAccount: (a: {
    id: string;
    name?: string | null;
    color?: string | null;
    prefixes: string[];
    dir?: string | null;
    copy_shared: boolean;
    install_plugins: boolean;
  }) => invoke<AddAccountResult>("add_account", { ...a }),
  /** Campos ausentes não mudam. `prefixes` presente **substitui** as regras da conta. */
  updateAccount: (a: { id: string; name?: string; color?: string; default_model?: string; prefixes?: string[] }) =>
    invoke<AccountView>("update_account", { ...a }),
  removeAccount: (id: string) => invoke<void>("remove_account", { id }),
  setDefaultAccount: (id: string) => invoke<void>("set_default_account", { id }),
  addRule: (prefix: string, account: string) => invoke<void>("add_rule", { prefix, account }),
  removeRule: (prefix: string) => invoke<void>("remove_rule", { prefix }),
  /** `account: null` remove o override do projeto. */
  setOverride: (project: string, account: string | null) => invoke<void>("set_override", { project, account }),
  /** Volta logo; o resultado chega no evento `account-login-finished`. */
  loginAccount: (id: string) => invoke<void>("login_account", { id }),
  authStatus: (id: string) => invoke<unknown>("auth_status", { id }),

  // ---- conversas ----
  listProjects: (account?: string | null) => invoke<AccountTree[]>("list_projects", { account: account ?? null }),
  loadTranscript: (path: string) => invoke<Transcript>("load_transcript", { path }),
  renameSession: (account: string, session: string, title: string | null) =>
    invoke<void>("rename_session", { account, session, title }),
  pinSession: (account: string, session: string, pinned: boolean) => invoke<void>("pin_session", { account, session, pinned }),
  archiveSession: (account: string, session: string, archived: boolean) =>
    invoke<void>("archive_session", { account, session, archived }),
  listSubagents: (session_path: string) => invoke<SubagentInfo[]>("list_subagents", { session_path }),
  /** CSS do realce de código (vem do `syntect`). O chat injeta num `<style>`. */
  syntaxCss: () => invoke<string>("syntax_css"),
  openUrl: (url: string) => invoke<void>("open_url", { url }),
  /** Abre uma janela nova só com a aba `tab`, em `x`/`y` da tela (aba arrastada para fora). */
  openTabWindow: (tab: TabKind, x: number, y: number, width: number, height: number) =>
    invoke<string>("window_open_tab", { tab, x, y, width, height }),
  revealPath: (path: string) => invoke<void>("reveal_path", { path }),

  // ---- abrir pasta ----
  /** Abre o seletor nativo de pasta. `null` = o usuário cancelou. */
  pickFolder: (start_in?: string | null) => invoke<PickedFolder | null>("pick_folder", { start_in: start_in ?? null }),
  /** Salva a pasta na config (e o override, se a conta for outra que não a sugerida). */
  openFolder: (path: string, account: string | null) => invoke<PickedFolder>("open_folder", { path, account }),
  forgetFolder: (path: string) => invoke<void>("forget_folder", { path }),

  // ---- copiar histórico entre contas ----
  planProjectCopy: (project: string, from: string, to: string) => invoke<CopyPlanView>("plan_project_copy", { project, from, to }),
  /** O andamento chega em `migrate-progress` com o mesmo `job`. */
  applyProjectCopy: (job: string, project: string, from: string, to: string) =>
    invoke<string[]>("apply_project_copy", { job, project, from, to }),

  // ---- primeira execução ----
  /** Valida um caminho **sem** gravar (mostra a versão antes de confirmar). */
  checkClaudePath: (path: string | null) => invoke<{ path: string; version: string; auto: boolean }>("check_claude_path", { path }),
  /** Valida e grava. `null` volta para a detecção automática. */
  setClaudePath: (path: string | null) => invoke<{ path: string; version: string; auto: boolean }>("set_claude_path", { path }),

  // ---- preferências visuais (design system) ----
  getUiPrefs: () => invoke<UiPrefsView>("get_ui_prefs"),
  /** Grava tema e/ou nível de efeitos e reaplica o Mica/Acrylic da janela. */
  setUiPrefs: (p: { theme?: string; effects?: string }) => invoke<UiPrefsView>("set_ui_prefs", { ...p }),
  /** Reaplica o vidro sem gravar nada (tema `tahoe` quando o Windows troca de modo). */
  refreshWindowGlass: () => invoke<UiPrefsView>("refresh_window_glass"),
};

/* =============================================================================================
   Diálogos nativos
   ============================================================================================= */

/** Seletor de arquivo filtrando executáveis (achar o `claude.exe`). `null` = cancelou. */
export async function pickExecutable(): Promise<string | null> {
  if (!isTauri) throw new Error("fora do app Tauri: seletor de arquivo indisponível");
  const { open } = await import("@tauri-apps/plugin-dialog");
  const r = await open({
    multiple: false,
    directory: false,
    title: "Selecione o executável do Claude Code",
    filters: [{ name: "Executável", extensions: ["exe", "cmd", "bat"] }],
  });
  return typeof r === "string" && r ? r : null;
}

/* =============================================================================================
   Controle da janela
   ---------------------------------------------------------------------------------------------
   A janela é sem moldura (`decorations: false`), então arrastar, maximizar, redimensionar e
   fechar são nossos. Usamos a API do Tauri (e não um HWND nosso) de propósito: assim o encaixe
   nas laterais, o `Win+seta` e o duplo clique continuam sendo os do Windows.

   As permissões correspondentes estão em `src-tauri/capabilities/default.json`
   (`core:window:allow-*`); sem elas estas chamadas rejeitam.
   ============================================================================================= */

/** Direções do `startResizeDragging` — uma para cada borda e cada canto. */
export type ResizeDir = "North" | "South" | "East" | "West" | "NorthEast" | "NorthWest" | "SouthEast" | "SouthWest";

async function win() {
  const { getCurrentWindow } = await import("@tauri-apps/api/window");
  return getCurrentWindow();
}

export const windowApi = {
  /**
   * Começa a arrastar a janela. O atributo `data-tauri-drag-region` no HTML já faz isso (e o
   * duplo clique para maximizar), mas chamamos à mão quando o elemento também precisa reagir ao
   * clique — é o caso da faixa de abas, onde um `data-tauri-drag-region` engoliria o clique.
   */
  startDragging: async () => void (isTauri && (await win()).startDragging()),
  minimize: async () => void (isTauri && (await win()).minimize()),
  toggleMaximize: async () => void (isTauri && (await win()).toggleMaximize()),
  close: async () => void (isTauri && (await win()).close()),
  isMaximized: async () => (isTauri ? (await win()).isMaximized() : false),
  /** Redimensiona a partir de uma borda ou canto (as alças invisíveis da casca). */
  startResizeDragging: async (dir: ResizeDir) => void (isTauri && (await win()).startResizeDragging(dir)),
  /** Avisa quando a janela é redimensionada (serve para saber se ficou maximizada). */
  onResized: async (cb: () => void): Promise<Unlisten> => {
    if (!isTauri) return () => undefined;
    return (await win()).onResized(() => cb());
  },
};
