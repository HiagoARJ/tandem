/**
 * Motor de temas do Tandem — a API do design system.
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
  /** Tema claro fixo (não segue o Windows). */
  light?: boolean;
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
  // Do OpenShark, com cena animada em canvas (`shell/ThemeScene.tsx`).
  { id: "constellation", name: "Constelação", hint: "Céu escuro com partículas que seguem o cursor", auto: false, swatch: ["#9aa5ff", "#c4b5fd", "#c8d0ff"] },
  // Do canvas "Temas modernos — Rust + React" (claude.ai), completos como no OpenShark: cena
  // animada, fontes, raios e estilo de componente em `themes-scenes.css`. Os claros têm `light: true`.
  { id: "liquid", name: "Liquid Glass", hint: "Claro e translúcido — anil, rosa e menta", auto: false, light: true, swatch: ["#3a2bd9", "#9c0054", "#005a47"] },
  { id: "boreal", name: "Aurora Boreal", hint: "Escuro e luminoso — violeta, ciano e verde-boreal", auto: false, swatch: ["#c4b5fd", "#67e8f9", "#6ef7c0"] },
  { id: "ferrugem", name: "Ferrugem", hint: "Escuro e quente — brasa, âmbar e cobre", auto: false, swatch: ["#ffb347", "#ff9c60", "#ffd08a"] },
  { id: "terminal", name: "Terminal Neon", hint: "Escuro e monoespaçado — verde neon e âmbar", auto: false, swatch: ["#39ff88", "#ffd23f", "#a6ffc8"] },
  { id: "bento", name: "Bento Claro", hint: "Claro e neutro — azul, grafite e pedra", auto: false, light: true, swatch: ["#1044ce", "#2b2b31", "#57534e"] },
  { id: "brutal", name: "Neo-Brutal", hint: "Claro e chapado — rosa, azul elétrico e amarelo", auto: false, light: true, swatch: ["#a80048", "#283cd5", "#645100"] },
  { id: "synthwave", name: "Synthwave", hint: "Escuro e retrô — rosa neon, ciano e laranja", auto: false, swatch: ["#ff8fb8", "#3df5ff", "#ffb13d"] },
  { id: "papel", name: "Papel & Tinta", hint: "Claro e impresso — vermelho de tinta, sépia e azul-tinteiro", auto: false, light: true, swatch: ["#9f1502", "#4a4339", "#2b4a6f"] },
  { id: "abissal", name: "Abissal", hint: "Escuro e profundo — verde-água, violeta e azul-marinho", auto: false, swatch: ["#2cf6d0", "#c5a9ff", "#7fdcff"] },
  { id: "holo", name: "Holográfico", hint: "Claro e iridescente — lilás, ciano e rosa", auto: false, light: true, swatch: ["#4a31c9", "#005c6d", "#9c1868"] },
  { id: "argila", name: "Argila", hint: "Claro e fofo — roxo, rosa-chiclete e menta", auto: false, light: true, swatch: ["#4d25d4", "#990953", "#005943"] },
  { id: "noir", name: "Noir", hint: "Escuro e austero — branco, cinza e um vermelho", auto: false, swatch: ["#fafafa", "#ff8a80", "#c4c4c4"] },
  { id: "musgo", name: "Musgo", hint: "Claro e orgânico — verde-musgo, terracota e sálvia", auto: false, light: true, swatch: ["#2a5836", "#89350f", "#455520"] },
  { id: "blueprint", name: "Blueprint", hint: "Escuro e técnico — amarelo de cota, branco e azul-cianótipo", auto: false, swatch: ["#ffd23f", "#f2f7ff", "#b5dbff"] },
  { id: "deco", name: "Déco", hint: "Escuro e dourado — ouro, bronze e marfim", auto: false, swatch: ["#e6c26e", "#d9ae55", "#fff4cf"] },
  { id: "gelo", name: "Gelo", hint: "Claro e gelado — cobalto, ciano-gelo e aço", auto: false, light: true, swatch: ["#004e9c", "#005770", "#37536e"] },
  { id: "pixel", name: "Pixel", hint: "Escuro e 8-bit — amarelo, verde e ciano", auto: false, swatch: ["#ffd48a", "#a7f070", "#73eff7"] },
  { id: "memphis", name: "Memphis", hint: "Claro e pop — rosa, turquesa e roxo", auto: false, light: true, swatch: ["#a7004b", "#005e55", "#3f3fc2"] },
  { id: "relevo", name: "Relevo", hint: "Claro e macio — azul, ardósia e cinza-névoa", auto: false, light: true, swatch: ["#0a3ab7", "#3f495a", "#00505a"] },
  { id: "cosmos", name: "Cosmos", hint: "Escuro e estelar — ouro, violeta e rosa-nebulosa", auto: false, swatch: ["#f5c95b", "#c9b8ff", "#f0a6d8"] },
  { id: "mesh", name: "Mesh", hint: "Claro sobre cor viva — violeta, magenta e ciano", auto: false, light: true, swatch: ["#4b1fd1", "#a3134b", "#005b6f"] },
  { id: "sakura", name: "Sakura", hint: "Claro e delicado — rosa-cereja, pétala e matchá", auto: false, light: true, swatch: ["#9a1e4e", "#8e2e53", "#3a5924"] },
  { id: "turbo", name: "Turbo", hint: "Escuro e veloz — verde-limão, vermelho e prata", auto: false, swatch: ["#d7ff2f", "#ffa0a7", "#c4c8d0"] },
  { id: "suico", name: "Suíço", hint: "Claro e rigoroso — vermelho, preto e cinza", auto: false, light: true, swatch: ["#aa0300", "#0a0a0a", "#333333"] },
  { id: "lousa", name: "Lousa", hint: "Escuro e escolar — giz amarelo, rosa e azul", auto: false, swatch: ["#f7e27c", "#ffc0ce", "#a0d9f1"] },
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

const THEME_KEY = "tandem.ui";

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
  if (def?.auto) return systemDark ? "dark" : "light";
  return def?.light ? "light" : "dark";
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
