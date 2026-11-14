/**
 * Motor de temas do Relay — a API do design system.
 *
 * Responsabilidades:
 * 1. escrever os atributos que o `styles.css` lê no `<html>`
 *    (`data-theme`, `data-mode`, `data-fx`, `data-motion`, `data-backdrop`, `data-maximized`);
 * 2. persistir a escolha nos **dois** lugares: `localStorage` (para o primeiro quadro, antes do
 *    IPC) e `config.toml` pelo backend (fonte da verdade, e é de lá que o Rust sabe se aplica o
 *    Mica claro ou escuro quando a janela abre);
 * 3. acompanhar o sistema: claro/escuro do Windows (só o tema `tahoe` usa) e movimento reduzido;
 * 4. manter o reflexo especular (`.lustre`) com **um** ouvinte no documento, não um por cartão.
 *
 * Como usar num componente:
 *
 *     const theme = useTheme((s) => s.theme);       // id do tema em vigor (já com a prévia)
 *     const fx = useTheme((s) => s.fx);             // "full" | "subtle" | "off"
 *     useTheme.getState().setTheme("ocean");        // troca e persiste
 *     useTheme.getState().previewTheme("sunset");   // prévia (passar o mouse), não persiste
 *     useTheme.getState().previewTheme(null);       // volta ao escolhido
 *
 * Importado pelo `main.tsx` ANTES do `App`, para os atributos já estarem certos no 1º quadro.
 */

import { create } from "zustand";
import { FX_LEVELS, THEME_IDS, type BackdropKind, type FxLevel, type ThemeId } from "../lib/types";
import { api, isTauri, windowApi } from "../lib/tauri";

/* =============================================================================================
   Catálogo
   ============================================================================================= */

export interface ThemeDef {
  id: ThemeId;
  name: string;
  /** Uma linha, mostrada no seletor. */
  hint: string;
  /** Acompanha o claro/escuro do Windows? Só o `tahoe`. */
  auto: boolean;
  /** Três cores para a amostra do seletor (acento, acento 2, acento 3 no modo escuro). */
  swatch: [string, string, string];
}

export const THEMES: ThemeDef[] = [
  { id: "aurora", name: "Aurora", hint: "Escuro e vibrante — violeta, ciano e magenta", auto: false, swatch: ["#a78bfa", "#22d3ee", "#f472b6"] },
  { id: "tahoe", name: "Tahoe", hint: "Vidro neutro, segue o claro/escuro do Windows", auto: true, swatch: ["#60a5fa", "#38bdf8", "#a78bfa"] },
  { id: "sunset", name: "Sunset", hint: "Escuro quente — laranja, coral e âmbar", auto: false, swatch: ["#fb923c", "#fb7185", "#fbbf24"] },
  { id: "ocean", name: "Ocean", hint: "Escuro frio — ciano, turquesa e índigo", auto: false, swatch: ["#38bdf8", "#2dd4bf", "#818cf8"] },
  { id: "forest", name: "Forest", hint: "Escuro verde — esmeralda, lima e turquesa", auto: false, swatch: ["#34d399", "#a3e635", "#2dd4bf"] },
  { id: "mono", name: "Mono", hint: "Cinza puro, sem matiz", auto: false, swatch: ["#e4e4e7", "#a1a1aa", "#52525b"] },
];

export interface FxDef {
  id: FxLevel;
  name: string;
  hint: string;
}

export const FX: FxDef[] = [
  { id: "full", name: "Completo", hint: "Vidro, brilhos e animações" },
  { id: "subtle", name: "Sutil", hint: "Metade do desfoque, sem brilhos animados" },
  { id: "off", name: "Desligado", hint: "Fundos sólidos, sem animação — para máquina fraca" },
];

const THEME_KEY = "relay.ui";

function isTheme(v: unknown): v is ThemeId {
  return typeof v === "string" && (THEME_IDS as readonly string[]).includes(v);
}

function isFx(v: unknown): v is FxLevel {
  return typeof v === "string" && (FX_LEVELS as readonly string[]).includes(v);
}

/* =============================================================================================
   Consultas ao sistema
   ============================================================================================= */

function mq(q: string): MediaQueryList | null {
  try {
    return window.matchMedia(q);
  } catch {
    return null;
  }
}

const mqDark = mq("(prefers-color-scheme: dark)");
const mqReduced = mq("(prefers-reduced-motion: reduce)");

/** O tema `theme` fica claro ou escuro, considerando o modo do Windows? */
function resolveMode(theme: ThemeId, systemDark: boolean): "dark" | "light" {
  const def = THEMES.find((t) => t.id === theme);
  return def?.auto && !systemDark ? "light" : "dark";
}

/* =============================================================================================
   Estado
   ============================================================================================= */

interface ThemeState {
  /** Tema escolhido (o que fica salvo). */
  chosen: ThemeId;
  /** Tema em PRÉVIA (passar o mouse no seletor). `null` = nenhuma. */
  preview: ThemeId | null;
  /** Tema em vigor = prévia ?? escolhido. É este que está no `<html>`. */
  theme: ThemeId;
  mode: "dark" | "light";
  fx: FxLevel;
  /** `reduced` vem do nível "off" OU do `prefers-reduced-motion` do Windows. */
  motion: "full" | "reduced";
  systemDark: boolean;
  /** O que o Rust conseguiu aplicar na janela. `none` = sem vidro (fundo sólido). */
  backdrop: BackdropKind;
  maximized: boolean;

  setTheme: (t: ThemeId) => void;
  previewTheme: (t: ThemeId | null) => void;
  setFx: (f: FxLevel) => void;
  /** Lê o estado real do backend e corrige a tela (chamado uma vez, no arranque). */
  syncFromBackend: () => Promise<void>;
  setMaximized: (v: boolean) => void;
}

function readCache(): { theme: ThemeId; fx: FxLevel } {
  try {
    const p = JSON.parse(localStorage.getItem(THEME_KEY) || "{}") as { theme?: unknown; effects?: unknown };
    return { theme: isTheme(p.theme) ? p.theme : "aurora", fx: isFx(p.effects) ? p.effects : "full" };
  } catch {
    return { theme: "aurora", fx: "full" };
  }
}

function writeCache(theme: ThemeId, fx: FxLevel) {
  try {
    localStorage.setItem(THEME_KEY, JSON.stringify({ theme, effects: fx }));
  } catch {
    /* janela privada ou storage bloqueado: o config.toml ainda guarda a escolha. */
  }
}

/** Escreve os atributos no `<html>`. É o único lugar que mexe no DOM raiz. */
function paint(s: Pick<ThemeState, "theme" | "mode" | "fx" | "motion" | "backdrop" | "maximized">) {
  const r = document.documentElement;
  r.setAttribute("data-theme", s.theme);
  r.setAttribute("data-mode", s.mode);
  r.setAttribute("data-fx", s.fx);
  r.setAttribute("data-motion", s.motion);
  // Com os efeitos desligados a janela é opaca, então o CSS trata como se não houvesse vidro.
  r.setAttribute("data-backdrop", s.fx === "off" ? "none" : s.backdrop);
  r.setAttribute("data-maximized", String(s.maximized));
}

const cache = readCache();
const systemDark0 = mqDark?.matches ?? true;
const reduced0 = mqReduced?.matches ?? false;

export const useTheme = create<ThemeState>((set, get) => {
  const inicial: ThemeState = {
    chosen: cache.theme,
    preview: null,
    theme: cache.theme,
    mode: resolveMode(cache.theme, systemDark0),
    fx: cache.fx,
    motion: reduced0 || cache.fx === "off" ? "reduced" : "full",
    systemDark: systemDark0,
    backdrop: cache.fx === "off" ? "none" : "mica",
    maximized: false,

    setTheme: (t) => {
      if (!isTheme(t)) return;
      const mode = resolveMode(t, get().systemDark);
      set({ chosen: t, preview: null, theme: t, mode });
      writeCache(t, get().fx);
      paint(get());
      // O backend reaplica o Mica (claro/escuro) e grava no config.toml. Se falhar, a troca
      // ainda vale nesta sessão — trocar de tema não pode virar erro.
      void api
        .setUiPrefs({ theme: t })
        // O backend fixa o tema da janela (escuro, ou "seguir o Windows" no tahoe), e isso muda
        // o que o WebView informa como claro/escuro do sistema. A resposta traz o valor certo.
        .then((p) => set({ backdrop: p.backdrop, systemDark: p.system_dark, mode: resolveMode(get().theme, p.system_dark) }))
        .then(() => paint(get()))
        .catch(() => undefined);
    },

    /**
     * Prévia: aplica o tema na tela inteira sem gravar nada. É o que dá o efeito de "passar o
     * mouse e já ver". Não mexe no Mica — o material da janela só troca quando a escolha é
     * confirmada, senão o DWM ficaria piscando a cada item do menu.
     */
    previewTheme: (t) => {
      const { chosen, systemDark } = get();
      const alvo = t && isTheme(t) ? t : chosen;
      set({ preview: t && isTheme(t) ? t : null, theme: alvo, mode: resolveMode(alvo, systemDark) });
      paint(get());
    },

    setFx: (f) => {
      if (!isFx(f)) return;
      set({ fx: f, motion: mqReduced?.matches || f === "off" ? "reduced" : "full" });
      writeCache(get().chosen, f);
      paint(get());
      void api
        .setUiPrefs({ effects: f })
        .then((p) => set({ backdrop: p.backdrop }))
        .then(() => paint(get()))
        .catch(() => undefined);
    },

    syncFromBackend: async () => {
      if (!isTauri) return;
      try {
        const p = await api.getUiPrefs();
        const theme = isTheme(p.theme) ? p.theme : "aurora";
        const fx = isFx(p.effects) ? p.effects : "full";
        set({
          chosen: theme,
          preview: null,
          theme,
          fx,
          systemDark: p.system_dark,
          mode: resolveMode(theme, p.system_dark),
          motion: mqReduced?.matches || fx === "off" ? "reduced" : "full",
          backdrop: p.backdrop,
          maximized: p.maximized,
        });
        writeCache(theme, fx);
        paint(get());
      } catch {
        /* sem backend (navegador): fica com o cache. */
      }
    },

    setMaximized: (v) => {
      if (get().maximized === v) return;
      set({ maximized: v });
      paint(get());
    },
  };
  return inicial;
});

/* =============================================================================================
   Ouvintes do sistema (instalados uma vez, no import)
   ============================================================================================= */

if (typeof document !== "undefined") {
  paint(useTheme.getState());

  // Claro/escuro do Windows: só mexe no tema `tahoe`, mas o Mica tem de trocar de variante em
  // qualquer caso (a borda e a sombra do DWM mudam de cor).
  mqDark?.addEventListener("change", (e) => {
    const s = useTheme.getState();
    useTheme.setState({ systemDark: e.matches, mode: resolveMode(s.theme, e.matches) });
    paint(useTheme.getState());
    void api
      .refreshWindowGlass()
      .then((p) => {
        useTheme.setState({ backdrop: p.backdrop });
        paint(useTheme.getState());
      })
      .catch(() => undefined);
  });

  // Movimento reduzido do Windows: força o modo reduzido, sem mexer no nível de efeitos.
  mqReduced?.addEventListener("change", (e) => {
    useTheme.setState({ motion: e.matches || useTheme.getState().fx === "off" ? "reduced" : "full" });
    paint(useTheme.getState());
  });

  /* ---- reflexo especular que segue o cursor -------------------------------------------------
     UM ouvinte no documento, não um por cartão. A cada quadro (no máximo) escreve `--mx`/`--my`
     no elemento `.lustre` sob o mouse, em pixels relativos a ele. O `styles.css` desenha o
     brilho num `::after`, então nada aqui mexe em layout.                                      */
  let atual: HTMLElement | null = null;
  let pend: { el: HTMLElement; x: number; y: number } | null = null;
  let raf = 0;

  const flush = () => {
    raf = 0;
    if (!pend) return;
    pend.el.style.setProperty("--mx", `${pend.x}px`);
    pend.el.style.setProperty("--my", `${pend.y}px`);
    pend = null;
  };

  document.addEventListener(
    "pointermove",
    (e) => {
      if (useTheme.getState().fx === "off") return;
      const alvo = (e.target as Element | null)?.closest?.(".lustre") as HTMLElement | null;
      if (alvo !== atual) {
        // Tira o brilho de onde o mouse saiu, senão fica um ponto de luz parado.
        atual?.style.removeProperty("--mx");
        atual?.style.removeProperty("--my");
        atual = alvo;
      }
      if (!alvo) return;
      const r = alvo.getBoundingClientRect();
      pend = { el: alvo, x: e.clientX - r.left, y: e.clientY - r.top };
      if (!raf) raf = requestAnimationFrame(flush);
    },
    { passive: true },
  );

  // Maximizada: muda o ícone do botão, o raio dos cantos e esconde as alças de redimensionar.
  void windowApi.onResized(() => {
    void windowApi.isMaximized().then((v) => useTheme.getState().setMaximized(v));
  });
  void windowApi.isMaximized().then((v) => useTheme.getState().setMaximized(v));
}

/* =============================================================================================
   Atalhos
   ============================================================================================= */

/** Nível de efeitos e movimento, para um componente decidir se vale animar algo caro. */
export function useFx(): { fx: FxLevel; reduced: boolean; glass: boolean } {
  const fx = useTheme((s) => s.fx);
  const motion = useTheme((s) => s.motion);
  const backdrop = useTheme((s) => s.backdrop);
  return { fx, reduced: motion === "reduced", glass: fx !== "off" && backdrop !== "none" };
}

/** Definição do tema em vigor (nome, dica, amostra). */
export function useThemeDef(): ThemeDef {
  const id = useTheme((s) => s.theme);
  return THEMES.find((t) => t.id === id) ?? THEMES[0]!;
}
