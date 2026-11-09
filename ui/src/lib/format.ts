/**
 * Formatação em português do Brasil: datas relativas, reset de limite, bytes, percentuais.
 * Porte de `ui-leptos/src/util.rs` (as mesmas regras e os mesmos textos).
 */

/** ISO 8601 -> ms desde 1970. `null` quando não dá para ler. */
export function parseMs(iso: string | null | undefined): number | null {
  if (!iso) return null;
  const v = Date.parse(iso);
  return Number.isNaN(v) ? null : v;
}

const p2 = (n: number) => String(n).padStart(2, "0");

/** "agora", "há 5 min", "14:32" (hoje), "ontem", "há 3 dias", "12/10/26". */
export function relTime(iso: string | null | undefined): string {
  const ms = parseMs(iso);
  if (ms == null) return "";
  const d = new Date(ms);
  const now = new Date();
  const diffMin = (now.getTime() - ms) / 60_000;
  const sameDay = d.toDateString() === now.toDateString();
  if (diffMin < 1) return "agora";
  if (diffMin < 60) return `há ${Math.floor(diffMin)} min`;
  if (sameDay) return `${p2(d.getHours())}:${p2(d.getMinutes())}`;
  const ontem = new Date(now);
  ontem.setDate(now.getDate() - 1);
  if (d.toDateString() === ontem.toDateString()) return "ontem";
  if (diffMin < 60 * 24 * 7) return `há ${Math.ceil(diffMin / 1440)} dias`;
  return `${p2(d.getDate())}/${p2(d.getMonth() + 1)}/${p2(d.getFullYear() % 100)}`;
}

/** Data e hora completas (para dica de ferramenta). */
export function fullTime(iso: string | null | undefined): string {
  const ms = parseMs(iso);
  if (ms == null) return "";
  const d = new Date(ms);
  return `${p2(d.getDate())}/${p2(d.getMonth() + 1)}/${d.getFullYear()} ${p2(d.getHours())}:${p2(d.getMinutes())}`;
}

/** "reinicia em 2h 10min" / "reinicia em 3 dia(s) 4h". */
export function resetIn(iso: string | null | undefined): string {
  const ms = parseMs(iso);
  if (ms == null) return "";
  const min = Math.round((ms - Date.now()) / 60_000);
  if (min <= 0) return "janela já reiniciou";
  if (min < 60) return `reinicia em ${min} min`;
  if (min < 60 * 24) return `reinicia em ${Math.floor(min / 60)}h ${p2(min % 60)}min`;
  return `reinicia em ${Math.floor(min / 1440)} dia(s) ${Math.floor((min % 1440) / 60)}h`;
}

/** "há 12 min" a partir de um instante em ms. */
export function ageMs(ms: number): string {
  if (ms <= 0) return "-";
  const min = Math.floor((Date.now() - ms) / 60_000);
  if (min <= 0) return "agora";
  if (min < 60) return `há ${min} min`;
  if (min < 2880) return `há ${Math.floor(min / 60)} h`;
  return `há ${Math.floor(min / 1440)} dias`;
}

/** "12,4 MB" / "840 KB" (vírgula decimal, como no resto do app). */
export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${Math.round(bytes)} B`;
  if (bytes < 1_048_576) return `${Math.round(bytes / 1024)} KB`;
  if (bytes < 1_073_741_824) return `${(bytes / 1_048_576).toFixed(1).replace(".", ",")} MB`;
  return `${(bytes / 1_073_741_824).toFixed(2).replace(".", ",")} GB`;
}

export function formatNumber(n: number): string {
  return n.toLocaleString("pt-BR");
}

/** "73%" */
export function pct(v: number): string {
  return `${Math.round(v)}%`;
}

/**
 * Faixa de uso de um limite. Decide a cor da barra e do número.
 * Os cortes (75 e 90) são os mesmos de `ui-leptos/src/util.rs::level_class`.
 */
export type Level = "ok" | "warn" | "crit";

export function level(percent: number): Level {
  if (percent >= 90) return "crit";
  if (percent >= 75) return "warn";
  return "ok";
}

/** Cor (token do tema) para uma faixa de uso. */
export function levelColor(percent: number): string {
  const l = level(percent);
  return l === "crit" ? "var(--danger-text)" : l === "warn" ? "var(--warn-text)" : "var(--ok-text)";
}

/** Divide um texto em pedaços, marcando o que casa com a busca (realce da barra lateral). */
export function highlight(text: string, query: string): { t: string; hit: boolean }[] {
  const q = query.trim().toLowerCase();
  if (!q) return [{ t: text, hit: false }];
  const out: { t: string; hit: boolean }[] = [];
  const low = text.toLowerCase();
  let i = 0;
  for (;;) {
    const at = low.indexOf(q, i);
    if (at < 0) {
      if (i < text.length) out.push({ t: text.slice(i), hit: false });
      return out;
    }
    if (at > i) out.push({ t: text.slice(i, at), hit: false });
    out.push({ t: text.slice(at, at + q.length), hit: true });
    i = at + q.length;
  }
}

/** Nome da pasta a partir do caminho completo (`C:\a\b` -> `b`). */
export function baseName(path: string): string {
  const parts = path.split(/[\\/]/).filter(Boolean);
  return parts[parts.length - 1] ?? path;
}

/** Uma linha por item, sem vazias e sem espaço nas pontas (campos de "uma por linha"). */
export function lines(s: string): string[] {
  return s
    .split("\n")
    .map((l) => l.trim())
    .filter(Boolean);
}
