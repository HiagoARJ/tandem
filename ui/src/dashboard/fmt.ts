/**
 * Formatação em português do Brasil para o painel de consumo.
 *
 * Porte de `ui-leptos/src/dashboard/fmt.rs`, com as mesmas regras e os mesmos textos. O que
 * `src/lib/format.ts` já tem (datas relativas, reset, bytes, percentual de limite) **não** é
 * duplicado aqui — este arquivo só acrescenta o que é de dado numérico de gráfico e tabela.
 *
 * Regra que vale para tudo: **vírgula decimal e ponto de milhar**, e todo número que entra em
 * coluna ou em linha de gráfico sai com a classe `.tabular` no JSX (aqui só o texto).
 */

/** Separa milhares: 1234567 -> "1.234.567". */
export function int(n: number): string {
  return Math.round(n).toLocaleString("pt-BR");
}

/**
 * Decimal com vírgula e até `places` casas, sem zeros à direita inúteis.
 * `dec(4.5, 2)` -> "4,5"; `dec(1234.5, 1)` -> "1.234,5".
 */
export function dec(x: number, places = 1): string {
  if (!Number.isFinite(x)) return "—";
  return x.toLocaleString("pt-BR", { minimumFractionDigits: 0, maximumFractionDigits: places });
}

/**
 * Compacto com k/M/B: 950 -> "950", 12300 -> "12,3k", 4560000 -> "4,56M", 1.54e9 -> "1,54B".
 *
 * O número de casas cai conforme a magnitude (2 abaixo de 10, 1 abaixo de 100, 0 acima) para a
 * largura do texto ficar estável numa coluna.
 */
export function compact(x: number): string {
  if (!Number.isFinite(x)) return "—";
  const a = Math.abs(x);
  let v = x;
  let suf = "";
  if (a >= 1e9) {
    v = x / 1e9;
    suf = "B";
  } else if (a >= 1e6) {
    v = x / 1e6;
    suf = "M";
  } else if (a >= 1e3) {
    v = x / 1e3;
    suf = "k";
  } else {
    // Abaixo de mil: inteiro, a não ser que seja fração pequena (média por requisição, ritmo).
    return dec(x, a < 10 && !Number.isInteger(x) ? 1 : 0);
  }
  const av = Math.abs(v);
  return dec(v, av >= 100 ? 0 : av >= 10 ? 1 : 2) + suf;
}

/** Percentual de um valor já em pontos (87 -> "87%", 8.52 -> "8,5%"). */
export function pctOf(x: number): string {
  if (!Number.isFinite(x)) return "—";
  return `${dec(x, Math.abs(x) < 10 ? 1 : 0)}%`;
}

/** Razão 0–1 -> percentual com uma casa (0.8234 -> "82,3%"). */
export function ratio(x: number): string {
  if (!Number.isFinite(x)) return "—";
  return `${dec(x * 100, 1)}%`;
}

/** Duas casas fixas: 3.5 -> "3,50". */
function fixed2(x: number): string {
  if (!Number.isFinite(x)) return "—";
  return x.toLocaleString("pt-BR", { minimumFractionDigits: 2, maximumFractionDigits: 2 });
}

/** "US$ 1.234,56". */
export function usd(x: number): string {
  return `US$ ${fixed2(x)}`;
}

/** Moeda pelo código ISO: "R$ 12,00", "US$ 3,50", "€ 1,00". */
export function money(x: number, currency: string): string {
  const sym = currency === "BRL" ? "R$" : currency === "USD" ? "US$" : currency === "EUR" ? "€" : currency;
  return `${sym} ${fixed2(x)}`;
}

/* ---------------------------------------------------------------------------------------------
   Datas (unix em SEGUNDOS, salvo onde o nome diz `ms`)
   --------------------------------------------------------------------------------------------- */

const p2 = (n: number) => String(n).padStart(2, "0");

const DIAS_DOM = ["dom", "seg", "ter", "qua", "qui", "sex", "sáb"];
/** Dias começando na segunda — é a ordem das linhas do heatmap (`Report.heatmap`). */
export const DIAS_SEG = ["seg", "ter", "qua", "qui", "sex", "sáb", "dom"];
const MESES = ["jan", "fev", "mar", "abr", "mai", "jun", "jul", "ago", "set", "out", "nov", "dez"];

const at = (ts: number) => new Date(ts * 1000);

/** "14:10". */
export function time(ts: number): string {
  const d = at(ts);
  return `${p2(d.getHours())}:${p2(d.getMinutes())}`;
}

/** "09/11 14:10". */
export function dayTime(ts: number): string {
  const d = at(ts);
  return `${p2(d.getDate())}/${p2(d.getMonth() + 1)} ${p2(d.getHours())}:${p2(d.getMinutes())}`;
}

/** "09/11/2026". */
export function day(ts: number): string {
  const d = at(ts);
  return `${p2(d.getDate())}/${p2(d.getMonth() + 1)}/${d.getFullYear()}`;
}

/**
 * Instante curto, relativo ao dia: "14:10" (hoje), "amanhã 09:00", "ter 22:00" (esta semana),
 * "12/11 22:00" (mais longe). Recebe **ms**, porque é o que `resets_at` e `hits_100_at` dão.
 */
export function when(ms: number): string {
  const d = new Date(ms);
  const meiaNoite = (x: Date) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const dias = Math.round((meiaNoite(d) - meiaNoite(new Date())) / 86_400_000);
  const hm = `${p2(d.getHours())}:${p2(d.getMinutes())}`;
  if (dias === 0) return hm;
  if (dias === 1) return `amanhã ${hm}`;
  if (dias === -1) return `ontem ${hm}`;
  if (dias > 1 && dias <= 6) return `${DIAS_DOM[d.getDay()]} ${hm}`;
  return `${p2(d.getDate())}/${p2(d.getMonth() + 1)} ${hm}`;
}

/** Rótulo curto do eixo X conforme a granularidade. */
export function axisLabel(ts: number, gran: string): string {
  const d = at(ts);
  if (gran === "hour") return `${p2(d.getHours())}h`;
  if (gran === "month") return `${MESES[d.getMonth()]}/${p2(d.getFullYear() % 100)}`;
  return `${p2(d.getDate())}/${p2(d.getMonth() + 1)}`;
}

/** Rótulo completo de um bucket (título da dica). */
export function bucketLabel(ts: number, gran: string): string {
  const d = at(ts);
  const dia = DIAS_DOM[d.getDay()];
  if (gran === "hour") {
    const h = p2(d.getHours());
    return `${dia}, ${p2(d.getDate())}/${p2(d.getMonth() + 1)} ${h}:00–${h}:59`;
  }
  if (gran === "week") return `semana de ${day(ts)}`;
  if (gran === "month") return axisLabel(ts, gran);
  return `${dia}, ${day(ts)}`;
}

/**
 * Duração curta a partir de minutos: "42 min", "3h 10min", "2 d 4h".
 * Usada na contagem para o reset e no "faltam X".
 */
export function dur(min: number): string {
  const m = Math.max(0, Math.round(min));
  if (m < 60) return `${m} min`;
  if (m < 1440) return `${Math.floor(m / 60)}h ${p2(m % 60)}min`;
  return `${Math.floor(m / 1440)} d ${Math.floor((m % 1440) / 60)}h`;
}

/** "há 3 min" a partir da idade em MINUTOS (é como `AccountLimits.age_min` chega). */
export function ageMin(min: number | null): string {
  if (min == null) return "sem dados";
  if (min < 1) return "agora";
  if (min < 60) return `há ${Math.floor(min)} min`;
  if (min < 48 * 60) return `há ${Math.floor(min / 60)} h`;
  return `há ${Math.floor(min / 1440)} dias`;
}

/* ---------------------------------------------------------------------------------------------
   Nomes
   --------------------------------------------------------------------------------------------- */

/** "claude-opus-5-5-20261001" -> "opus-5-5". */
export function model(m: string): string {
  const s = m.startsWith("claude-") ? m.slice(7) : m;
  const i = s.lastIndexOf("-");
  const tail = i >= 0 ? s.slice(i + 1) : "";
  return tail.length === 8 && /^\d+$/.test(tail) ? s.slice(0, i) : s;
}

/** Última parte de um caminho (`C:\a\b` -> `b`). */
export function base(p: string): string {
  const parts = p.split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] ?? p;
}

/** "2026-11-08 14:00" -> "08/11/2026 14:00" (os picos vêm como rótulo de bucket). */
export function peakLabel(s: string): string {
  const [d, ...rest] = s.split(" ");
  const p = (d ?? "").split("-");
  const data = p.length === 3 ? `${p[2]}/${p[1]}/${p[0]}` : d;
  return rest.length ? `${data} ${rest.join(" ")}` : (data ?? s);
}

/** "AAAA-MM-DD" (valor de `<input type="date">`) -> unix segundos da meia-noite local. */
export function dateInputToTs(s: string): number | null {
  if (s.length !== 10) return null;
  const v = new Date(`${s}T00:00:00`).getTime();
  return Number.isNaN(v) ? null : Math.floor(v / 1000);
}

/** Unix segundos -> "AAAA-MM-DD" local. */
export function tsToDateInput(ts: number): string {
  const d = at(ts);
  return `${d.getFullYear()}-${p2(d.getMonth() + 1)}-${p2(d.getDate())}`;
}
