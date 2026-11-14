/**
 * Saída de terminal -> linhas com cor, para o painel "Execução".
 *
 * O painel não é um emulador de terminal: ele entende o que um servidor de desenvolvimento de
 * fato escreve — cores (SGR), `\r` para reescrever a linha (barras de progresso) e "limpar a
 * tela" (o modo watch do Nest e do Vite limpam a cada recompilação). O resto das sequências de
 * controle (mover cursor, título da janela) é descartado em silêncio.
 *
 * As 16 cores básicas viram tokens do tema, para ter contraste no claro e no escuro; as de 256
 * cores e RGB são usadas como vieram.
 */

export interface Seg {
  text: string;
  color?: string;
  bold?: boolean;
  dim?: boolean;
  italic?: boolean;
  underline?: boolean;
  /** Trecho que é um endereço `http(s)://`. */
  href?: string;
}

export type Line = Seg[];

/** Cores 30–37 e 90–97 nos tokens do tema. */
const BASE = [
  "var(--text-3)", // preto
  "var(--danger-text)",
  "var(--ok-text)",
  "var(--warn-text)",
  "var(--info-text)",
  "var(--accent-2-text)", // magenta
  "var(--accent-3-text)", // ciano
  "var(--text-1)", // branco
];

const CUBO = [0, 95, 135, 175, 215, 255];

/** Cor da paleta de 256. */
function cor256(n: number): string | undefined {
  if (n < 0 || n > 255) return undefined;
  if (n < 16) return BASE[n % 8];
  if (n >= 232) {
    const v = 8 + (n - 232) * 10;
    return `rgb(${v},${v},${v})`;
  }
  const i = n - 16;
  return `rgb(${CUBO[Math.floor(i / 36)]},${CUBO[Math.floor(i / 6) % 6]},${CUBO[i % 6]})`;
}

type Estilo = Omit<Seg, "text" | "href">;

/** Aplica os parâmetros de um SGR (`ESC[1;31m`) ao estilo corrente. */
function sgr(estilo: Estilo, params: number[]): Estilo {
  let e = { ...estilo };
  for (let i = 0; i < params.length; i++) {
    const p = params[i]!;
    if (p === 0) e = {};
    else if (p === 1) e.bold = true;
    else if (p === 2) e.dim = true;
    else if (p === 3) e.italic = true;
    else if (p === 4) e.underline = true;
    else if (p === 22) e.bold = e.dim = undefined;
    else if (p === 23) e.italic = undefined;
    else if (p === 24) e.underline = undefined;
    else if (p >= 30 && p <= 37) e.color = BASE[p - 30];
    else if (p >= 90 && p <= 97) e.color = BASE[p - 90];
    else if (p === 39) e.color = undefined;
    else if (p === 38 || p === 48) {
      // 38;5;n (paleta) ou 38;2;r;g;b (RGB). O 48 é fundo: consome os parâmetros e ignora.
      const modo = params[i + 1];
      const cor = modo === 5 ? cor256(params[i + 2] ?? -1) : modo === 2 ? `rgb(${params[i + 2] ?? 0},${params[i + 3] ?? 0},${params[i + 4] ?? 0})` : undefined;
      i += modo === 5 ? 2 : modo === 2 ? 4 : 0;
      if (p === 38) e.color = cor;
    }
  }
  return e;
}

// CSI: ESC [ parâmetros letra · OSC: ESC ] ... (BEL | ESC \) · ESC c: reinicia o terminal.
// eslint-disable-next-line no-control-regex
const CONTROLE = /\x1b\[([0-9;?]*)([A-Za-z])|\x1b\][^\x07\x1b]*(?:\x07|\x1b\\)|\x1b([c=>78])|\r\n|\r|\n|[\x00-\x08\x0b\x0c\x0e-\x1a]/g;

const URL = /https?:\/\/[^\s"'<>)\]]+/g;

/** Parte um trecho de texto nos endereços que ele contém. */
function comLinks(text: string, estilo: Estilo, out: Line): void {
  let fim = 0;
  for (const m of text.matchAll(URL)) {
    const i = m.index ?? 0;
    // Pontuação colada no fim da frase não faz parte do endereço.
    const url = m[0].replace(/[.,;:!?]+$/, "");
    if (i > fim) out.push({ ...estilo, text: text.slice(fim, i) });
    out.push({ ...estilo, text: url, href: url });
    fim = i + url.length;
  }
  if (fim < text.length) out.push({ ...estilo, text: text.slice(fim) });
}

/**
 * Converte a saída acumulada em linhas. `max`: só as últimas N linhas (a saída de um servidor
 * rodando há horas não precisa estar inteira na tela).
 */
export function parseAnsi(raw: string, max = 2000): Line[] {
  let linhas: Line[] = [];
  let atual: Line = [];
  let estilo: Estilo = {};
  let pos = 0;
  /** O último controle foi um `\r` sozinho: o próximo texto reescreve a linha. */
  let voltou = false;

  const texto = (t: string) => {
    if (!t) return;
    if (voltou) {
      atual = [];
      voltou = false;
    }
    comLinks(t, estilo, atual);
  };

  for (const m of raw.matchAll(CONTROLE)) {
    const i = m.index ?? 0;
    texto(raw.slice(pos, i));
    pos = i + m[0].length;
    const tok = m[0];
    if (tok === "\n" || tok === "\r\n") {
      linhas.push(atual);
      atual = [];
      voltou = false;
    } else if (tok === "\r") {
      voltou = true;
    } else if (m[2] === "m") {
      estilo = sgr(estilo, (m[1] ?? "").split(";").map((n) => (n === "" ? 0 : Number(n))));
    } else if ((m[2] === "J" && (m[1] === "2" || m[1] === "3")) || m[3] === "c") {
      // Limpar a tela: o que veio antes sai, como num terminal.
      linhas = [];
      atual = [];
    } else if (m[2] === "K" && (m[1] === "2" || m[1] === "1")) {
      atual = [];
    }
  }
  texto(raw.slice(pos));
  if (atual.length) linhas.push(atual);
  return linhas.length > max ? linhas.slice(linhas.length - max) : linhas;
}
