/**
 * Gráficos do painel, em **SVG desenhado à mão**. Nenhuma biblioteca, nenhum CDN.
 *
 * - [`StackedTokens`] — barras empilhadas por tipo de token na granularidade escolhida;
 * - [`LimitHistory`] — linha do % de 5h e semanal ao longo do tempo, com os resets marcados;
 * - [`BlocksChart`] — blocos de 5h, com o ancorado e o reconstruído visualmente diferentes;
 * - [`Heatmap`] — dia da semana × hora.
 *
 * ===== DECISÕES QUE VALEM PARA TODOS =====
 *
 * **Cor.** Série de dados só sai da paleta categórica (`--cat-1`..`--cat-8`), eixo em
 * `--viz-axis`, grade em `--viz-grid`, trilha em `--track`. Nenhum hex solto: uma cor inventada
 * aqui não sobreviveria à troca de tema (e as oito já estão verificadas em 3:1).
 *
 * **Largura real, não `viewBox` escalado.** A largura vem do contêiner por `ResizeObserver`
 * ([`useWidth`]) e o `viewBox` é 1:1 com os pixels. Se a gente escalasse o `viewBox`, o texto do
 * eixo escalaria junto e sairia de tamanho.
 *
 * **Dica.** O alvo do mouse NÃO é um elemento do SVG: é uma camada de `<div>` por cima, com uma
 * posição absoluta por banda ([`HitLayer`]). Assim a dica é o componente `Tooltip` do design
 * system (portal, vidro nível 3, várias linhas, funciona dentro de contêiner rolável) e o alvo
 * também recebe foco pelo teclado. Um `<span>` dentro de `<svg>` nasceria no namespace do SVG e
 * não teria caixa nenhuma para a dica se ancorar.
 *
 * **Movimento.** A entrada é animada (barra crescendo da linha de base, linha se desenhando,
 * célula aparecendo) com as molas de `lib/motion.ts`. Com `useFx().reduced` — que já cobre o
 * `prefers-reduced-motion` do Windows e o nível de efeitos "off" — o gráfico é desenhado direto
 * no valor final, sem animação.
 */

import { motion, useReducedMotion } from "motion/react";
import { useCallback, useEffect, useId, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { cn } from "../lib/cn";
import { dataBar, EASE_OUT, stagger } from "../lib/motion";
import { useFx } from "../stores/theme";
import { Tooltip } from "../components/Tooltip";
import * as fmt from "./fmt";
import {
  catColor,
  sumNew,
  sumProcessed,
  TOKEN_LAYERS,
  type Block,
  type Bucket,
  type Granularity,
  type SnapPoint,
} from "./types";

/* =============================================================================================
   Medidas e escalas
   ============================================================================================= */

/** Margens do desenho: a esquerda é larga porque leva os rótulos do eixo Y ("1,23M"). */
const ML = 58;
const MR = 14;
const MT = 10;
const MB = 26;

/**
 * Largura em pixels do contêiner, acompanhando o redimensionamento.
 *
 * `ResizeObserver` em vez do `setInterval` de 700 ms que a versão Leptos usava: a aba inativa
 * tem largura 0 (fica `display:none`), e o observador avisa no instante em que ela reaparece,
 * sem gastar quadro nenhum enquanto nada muda.
 */
export function useWidth(): [(el: HTMLDivElement | null) => void, number] {
  const [w, setW] = useState(0);
  const el = useRef<HTMLDivElement | null>(null);
  const obs = useRef<ResizeObserver | null>(null);

  const ref = useCallback((node: HTMLDivElement | null) => {
    el.current = node;
    obs.current?.disconnect();
    if (!node) return;
    const medir = () => {
      const cw = node.clientWidth;
      // Largura 0 = aba escondida: manter a última boa evita o gráfico "piscar" vazio na volta.
      if (cw > 0) setW((v) => (Math.abs(cw - v) >= 1 ? cw : v));
    };
    medir();
    const o = new ResizeObserver(medir);
    o.observe(node);
    obs.current = o;
  }, []);

  useEffect(() => () => obs.current?.disconnect(), []);
  return [ref, w];
}

/**
 * Passo e máximo "redondos" para um eixo de 0 a `v`, com cerca de `ticks` divisões.
 * Porte de `nice_scale` do Leptos (1 / 2 / 2,5 / 5 / 10 na mesma ordem de grandeza).
 */
export function niceScale(v: number, ticks = 4): { step: number; max: number } {
  if (!(v > 0) || !Number.isFinite(v)) return { step: 1, max: Math.max(1, ticks) };
  const bruto = v / Math.max(1, ticks);
  const mag = 10 ** Math.floor(Math.log10(bruto));
  const n = bruto / mag;
  const step = mag * (n <= 1 ? 1 : n <= 2 ? 2 : n <= 2.5 ? 2.5 : n <= 5 ? 5 : 10);
  return { step, max: Math.ceil(v / step) * step };
}

/** De quantas em quantas bandas sai um rótulo no eixo X (mínimo `minPx` entre eles). */
function labelEvery(band: number, minPx: number): number {
  return Math.max(1, Math.ceil(minPx / Math.max(0.01, band)));
}

/* =============================================================================================
   Peças comuns
   ============================================================================================= */

/** Contêiner que mede a largura. `min-w-0` é obrigatório: sem ele o flex do pai não deixa encolher. */
function VizBox({ children, className }: { children: (w: number) => ReactNode; className?: string }) {
  const [ref, w] = useWidth();
  return (
    <div ref={ref} className={cn("relative w-full min-w-0 overflow-hidden", className)}>
      {/* Antes da primeira medição não dá para desenhar nada com o tamanho certo. */}
      {w > 0 ? children(w) : <div className="h-[200px]" aria-hidden />}
    </div>
  );
}

function VizEmpty({ children }: { children: ReactNode }) {
  return <p className="px-3 py-8 text-center text-sm text-muted">{children}</p>;
}

/** Grade horizontal e rótulos do eixo Y. */
function YAxis({ w, plotH, step, max, label }: { w: number; plotH: number; step: number; max: number; label: (v: number) => string }) {
  const n = Math.min(12, Math.round(max / step));
  return (
    <g aria-hidden>
      {Array.from({ length: n + 1 }, (_, i) => {
        const v = step * i;
        const y = MT + plotH - (plotH * v) / max;
        return (
          <g key={i}>
            <line x1={ML} x2={w - MR} y1={y} y2={y} stroke="var(--viz-grid)" strokeWidth={1} />
            <text x={ML - 8} y={y + 4} textAnchor="end" fontSize={11} fill="var(--viz-axis)">
              {label(v)}
            </text>
          </g>
        );
      })}
    </g>
  );
}

function Baseline({ w, y }: { w: number; y: number }) {
  return <line x1={ML} x2={w - MR} y1={y} y2={y} stroke="var(--line-strong)" strokeWidth={1} aria-hidden />;
}

/** Rótulo do eixo X. */
function XLabel({ x, y, children, anchor = "middle" }: { x: number; y: number; children: ReactNode; anchor?: "start" | "middle" | "end" }) {
  return (
    <text x={x} y={y} textAnchor={anchor} fontSize={11} fill="var(--viz-axis)" aria-hidden>
      {children}
    </text>
  );
}

/**
 * Um alvo de mouse sobre o SVG, com a dica do design system.
 *
 * O `<span>` do `Tooltip` recebe `block h-full w-full` e preenche o `<div>` posicionado, então a
 * dica se ancora na banda certa. O `tabIndex` de cada alvo é decidido pela [`HitLayer`] (um item
 * tabulável por gráfico, setas entre eles); o `Tooltip` abre no `focus` também.
 */
function Hit({
  left,
  top,
  width,
  height,
  tip,
  label,
  onClick,
  highlight = true,
}: {
  left: number;
  top: number;
  width: number;
  height: number;
  tip: ReactNode;
  label: string;
  onClick?: () => void;
  /** Pinta a banda no hover. Desligue onde o próprio elemento já reage (heatmap). */
  highlight?: boolean;
}) {
  return (
    <div className="pointer-events-auto absolute" style={{ left, top, width, height }}>
      <Tooltip content={tip} className="block h-full w-full" delay={80}>
        <div
          role={onClick ? "button" : "img"}
          aria-label={label}
          data-hit=""
          onClick={onClick}
          className={cn(
            // Sem `outline-none`: o anel global de `:focus-visible` é o que mostra, pelo teclado,
            // em qual barra/célula o foco está. A versão anterior escondia o anel e deixava só um
            // fundo quase invisível — a passada de teclado não achava o foco em nenhum gráfico.
            "h-full w-full rounded-[3px] focus-visible:outline-offset-1",
            // Só `background-color` muda no hover: nada de `backdrop-filter` aqui (são dezenas
            // de elementos, e cada um viraria uma camada de composição).
            highlight && "hover:bg-row-hover focus-visible:bg-row-hover",
            onClick && "cursor-pointer",
          )}
        />
      </Tooltip>
    </div>
  );
}

/** Uma linha da dica: amostra de cor, rótulo e valor alinhado. */
export function TipRow({ color, label, value }: { color?: string; label: ReactNode; value: ReactNode }) {
  return (
    <div className="flex items-center gap-2 leading-6">
      {color && <span className="h-2.5 w-2.5 shrink-0 rounded-[2px]" style={{ background: color }} aria-hidden />}
      <span className="min-w-0 flex-1 text-muted">{label}</span>
      <span className="tabular font-medium text-fg">{value}</span>
    </div>
  );
}

export function TipTitle({ children }: { children: ReactNode }) {
  return <div className="mb-1 font-semibold text-fg">{children}</div>;
}

/* =============================================================================================
   1. Série empilhada por tipo de token
   ============================================================================================= */

/**
 * Barras empilhadas. `hidden` é o conjunto de chaves de camada escondidas (legenda clicável).
 *
 * A **leitura de cache começa escondida** (quem decide é a página): ela é ~39x maior que os
 * tokens novos nos dados reais, e empilhada ela achata tudo o que importa num fio de 2 px.
 */
export function StackedTokens({
  buckets,
  gran,
  hidden,
  onToggle,
}: {
  buckets: Bucket[];
  gran: Granularity;
  hidden: Set<string>;
  onToggle: (key: string) => void;
}) {
  const { reduced } = useFx();
  const camadas = TOKEN_LAYERS.filter((l) => !hidden.has(l.key));

  return (
    <>
      <Legend hidden={hidden} onToggle={onToggle} />
      <VizBox>
        {(w) => {
          const h = 280;
          const plotW = w - ML - MR;
          const plotH = h - MT - MB;
          if (!buckets.length) return <VizEmpty>Sem uso no período.</VizEmpty>;
          if (!camadas.length) return <VizEmpty>Todas as camadas estão escondidas. Clique na legenda para mostrar alguma.</VizEmpty>;

          // Quantas barras cabem com largura legível. Em vez de desenhar 700 barras de 1 px (o
          // que a versão Leptos fazia), mostramos as mais recentes e dizemos quantas ficaram de
          // fora — é o mesmo critério do gráfico de blocos.
          const cabem = Math.max(6, Math.floor(plotW / 6));
          const cortados = Math.max(0, buckets.length - cabem);
          const bs = cortados ? buckets.slice(-cabem) : buckets;

          const visivel = (b: Bucket) => camadas.reduce((a, l) => a + l.of(b.sum.tokens), 0);
          const { step, max } = niceScale(Math.max(...bs.map(visivel)), 4);
          const n = bs.length;
          const band = plotW / n;
          const bw = Math.min(48, Math.max(1, band * 0.72));
          const every = labelEvery(band, 54);
          const esc = (v: number) => (plotH * v) / max;

          return (
            <>
              <svg
                width={w}
                height={h}
                viewBox={`0 0 ${w} ${h}`}
                role="img"
                aria-label={`Tokens por ${gran === "hour" ? "hora" : gran === "week" ? "semana" : gran === "month" ? "mês" : "dia"}, empilhados por tipo`}
                className="block"
              >
                <YAxis w={w} plotH={plotH} step={step} max={max} label={fmt.compact} />
                {bs.map((b, i) => {
                  const x0 = ML + band * i;
                  const x = x0 + (band - bw) / 2;
                  let acc = 0;
                  return (
                    <g key={b.start}>
                      {camadas.map((l, k) => {
                        const v = l.of(b.sum.tokens);
                        if (v <= 0) return null;
                        const hh = Math.max(0.5, esc(v));
                        const y = MT + plotH - acc - hh;
                        acc += hh;
                        return (
                          <motion.rect
                            key={l.key}
                            x={x}
                            width={bw}
                            fill={catColor(l.cat)}
                            // Um fio da cor do vidro separa as camadas empilhadas.
                            stroke="var(--glass-2)"
                            strokeWidth={0.5}
                            // A barra CRESCE da linha de base. `height`/`y` animados custam
                            // layout, mas são poucos elementos e `scaleY` deformaria a borda.
                            initial={reduced ? false : { y: MT + plotH, height: 0 }}
                            animate={{ y, height: hh }}
                            transition={{ ...dataBar, delay: reduced ? 0 : stagger(i, 0.004, 0.18) + k * 0.01 }}
                          />
                        );
                      })}
                      {i % every === 0 && <XLabel x={x0 + band / 2} y={h - 8}>{fmt.axisLabel(b.start, gran)}</XLabel>}
                    </g>
                  );
                })}
                <Baseline w={w} y={MT + plotH} />
              </svg>

              {/* Camada de alvos do mouse, uma por banda. */}
              <HitLayer label="Tokens por período">
                {bs.map((b, i) => (
                  <Hit
                    key={b.start}
                    left={ML + band * i}
                    top={MT}
                    width={band}
                    height={plotH}
                    label={`${fmt.bucketLabel(b.start, gran)}: ${fmt.compact(sumNew(b.sum))} tokens novos`}
                    tip={
                      <>
                        <TipTitle>{fmt.bucketLabel(b.start, gran)}</TipTitle>
                        {TOKEN_LAYERS.map((l) => (
                          <TipRow
                            key={l.key}
                            color={catColor(l.cat)}
                            label={hidden.has(l.key) ? `${l.label} (escondida)` : l.label}
                            value={fmt.compact(l.of(b.sum.tokens))}
                          />
                        ))}
                        <div className="my-1 border-t border-line" />
                        <TipRow label="Tokens novos" value={fmt.compact(sumNew(b.sum))} />
                        <TipRow label="Processado (com cache)" value={fmt.compact(sumProcessed(b.sum))} />
                        <TipRow label="Requisições" value={fmt.int(b.sum.requests)} />
                        <TipRow label="Custo estimado" value={fmt.usd(b.sum.cost_usd)} />
                      </>
                    }
                  />
                ))}
              </HitLayer>

              {cortados > 0 && (
                <p className="mt-1 text-xs text-muted">
                  Mostrando os {fmt.int(bs.length)} períodos mais recentes de {fmt.int(buckets.length)}. Use uma granularidade maior (ou exporte a
                  série) para ver o resto.
                </p>
              )}
            </>
          );
        }}
      </VizBox>
    </>
  );
}

/**
 * Camada absoluta dos alvos de mouse, exatamente sobre o SVG — e o teclado do gráfico.
 *
 * `pointer-events-none` na camada (e `pointer-events-auto` em cada alvo) é importante: a camada
 * cobre o contêiner inteiro, inclusive o que vem DEPOIS do SVG — legenda do gráfico de blocos,
 * aviso de "mostrando os N mais recentes" —, e sem isso ela engoliria o clique e o hover desses
 * elementos.
 *
 * ===== TECLADO: UMA PARADA POR GRÁFICO (roving tabindex) =====
 * A primeira versão dava `tabIndex={0}` a cada alvo, e a passada só de teclado mediu o estrago:
 * **197 paradas de Tab dentro de gráficos** (o heatmap sozinho, 168 — uma por célula), e ~200 Tabs
 * para chegar em "Projetos". Agora o gráfico inteiro é UMA parada: Tab entra no item ativo, as
 * setas andam entre os itens (←/→ de um em um; ↑/↓ de uma linha inteira quando `cols` é dado,
 * que é o caso do heatmap), Home/End vão às pontas, e Tab sai do gráfico. A dica abre no item
 * focado, porque o `Tooltip` também ouve `focus`. Ao voltar, o foco cai no último item visitado.
 */
function HitLayer({ children, label, cols }: { children: ReactNode; label: string; cols?: number }) {
  const ref = useRef<HTMLDivElement>(null);

  const itens = () => [...(ref.current?.querySelectorAll<HTMLElement>("[data-hit]") ?? [])];

  // Depois de cada render: exatamente UM item com tabIndex 0 (o último visitado, se ainda existir;
  // senão o primeiro). Os itens mudam quando o filtro muda, então isso roda sempre.
  useLayoutEffect(() => {
    const todos = itens();
    if (!todos.length) return;
    const ativo = todos.find((e) => e.tabIndex === 0) ?? todos[0]!;
    for (const e of todos) e.tabIndex = e === ativo ? 0 : -1;
  });

  const focar = (alvo: HTMLElement, todos: HTMLElement[]) => {
    for (const e of todos) e.tabIndex = e === alvo ? 0 : -1;
    alvo.focus();
  };

  const onKeyDown = (ev: KeyboardEvent<HTMLDivElement>) => {
    const todos = itens();
    const i = todos.indexOf(document.activeElement as HTMLElement);
    if (i < 0) return;
    const passo = cols ?? 1;
    const destino: Record<string, number> = {
      ArrowRight: i + 1,
      ArrowLeft: i - 1,
      ArrowDown: i + passo,
      ArrowUp: i - passo,
      Home: 0,
      End: todos.length - 1,
    };
    const j = destino[ev.key];
    if (j == null) return;
    ev.preventDefault();
    focar(todos[Math.max(0, Math.min(todos.length - 1, j))]!, todos);
  };

  return (
    <div
      ref={ref}
      role="group"
      aria-label={`${label} — use as setas para percorrer`}
      onKeyDown={onKeyDown}
      // Foco por clique também move o "item ativo", para o Tab de volta cair onde se estava.
      onFocusCapture={(ev) => {
        const alvo = ev.target as HTMLElement;
        if (alvo.hasAttribute("data-hit")) for (const e of itens()) e.tabIndex = e === alvo ? 0 : -1;
      }}
      className="pointer-events-none absolute inset-0"
    >
      {children}
    </div>
  );
}

/** Legenda clicável das camadas de token. */
function Legend({ hidden, onToggle }: { hidden: Set<string>; onToggle: (key: string) => void }) {
  return (
    <div className="mb-1.5 flex flex-wrap items-center gap-x-1 gap-y-0.5">
      {TOKEN_LAYERS.map((l) => {
        const off = hidden.has(l.key);
        return (
          <button
            key={l.key}
            type="button"
            aria-pressed={!off}
            onClick={() => onToggle(l.key)}
            title={off ? "Mostrar esta camada" : "Esconder esta camada"}
            className={cn(
              "press inline-flex h-6 cursor-pointer items-center gap-1.5 rounded-sm px-2 text-xs transition-colors hover:bg-row-hover",
              off ? "text-muted line-through" : "text-fg-2",
            )}
          >
            <span
              className="h-2.5 w-2.5 shrink-0 rounded-[3px]"
              style={{ background: catColor(l.cat), opacity: off ? 0.35 : 1 }}
              aria-hidden
            />
            {l.label}
            {!l.isNew && <span className="text-2xs text-muted">(não é token novo)</span>}
          </button>
        );
      })}
    </div>
  );
}

/* =============================================================================================
   2. Histórico do % dos limites
   ============================================================================================= */

/**
 * Linha do % de cada janela por conta: **contínua** para a de 5h e **tracejada** para a semanal.
 * As verticais pontilhadas são os resets (onde a janela virou), e as horizontais são os limiares
 * de alerta configurados.
 *
 * A linha se **desenha** na entrada (`pathLength` de 0 a 1), que é o jeito de animar traço sem
 * animar layout.
 */
export function LimitHistory({
  points,
  from,
  to,
  thresholds,
  colorOf,
  nameOf,
}: {
  points: SnapPoint[];
  /** Intervalo do eixo X em ms. `from = null` = do primeiro ponto. */
  from: number | null;
  to: number;
  thresholds: number[];
  colorOf: (account: string) => string;
  nameOf: (account: string) => string;
}) {
  const { reduced } = useFx();
  return (
    <VizBox>
      {(w) => {
        const h = 240;
        const plotW = w - ML - MR;
        const plotH = h - MT - MB;
        const pts = points.filter((p) => p.kind === "five_hour" || p.kind === "seven_day");
        if (!pts.length) {
          return (
            <VizEmpty>
              Ainda sem histórico de limites no período. Os snapshots são gravados quando o CLI atualiza o cache ou quando chega um evento ao vivo de
              uma conversa aberta.
            </VizEmpty>
          );
        }
        const lo = from ?? Math.min(...pts.map((p) => p.ms));
        const hi = Math.max(to, lo + 60_000);
        const maxY = Math.max(100, ...pts.map((p) => p.percent));
        const xs = (ms: number) => ML + plotW * Math.min(1, Math.max(0, (ms - lo) / (hi - lo)));
        const ys = (p: number) => MT + plotH - plotH * Math.min(1, Math.max(0, p / maxY));

        // Agrupa por (conta, tipo de janela) e mantém em ordem de tempo.
        const grupos = new Map<string, SnapPoint[]>();
        for (const p of pts) {
          const k = `${p.account}\u0000${p.kind}`;
          const g = grupos.get(k);
          if (g) g.push(p);
          else grupos.set(k, [p]);
        }

        const linhas: { d: string; color: string; dashed: boolean; key: string }[] = [];
        const resets: { x: number; color: string; label: string; key: string }[] = [];
        const bolinhas: { x: number; y: number; color: string; p: SnapPoint; label: string; key: string }[] = [];

        for (const [k, lista] of grupos) {
          const [acc = "", kind = ""] = k.split("\u0000");
          const color = colorOf(acc);
          const dashed = kind === "seven_day";
          const nome = `${nameOf(acc)} · ${dashed ? "semanal" : "5h"}`;
          lista.sort((a, b) => a.ms - b.ms);
          let d = "";
          let ant: SnapPoint | null = null;
          for (const p of lista) {
            // Janela nova (outro `resets_at`): quebra a linha e marca o reset, senão o traço
            // desceria de 100% a 0% como se fosse consumo negativo.
            const nova = !!ant && ant.resets_at !== p.resets_at;
            if (nova && ant?.resets_at) {
              const ms = Date.parse(ant.resets_at);
              if (!Number.isNaN(ms) && ms >= lo && ms <= hi) {
                resets.push({ x: xs(ms), color, label: dashed ? "reset da semanal" : "reset de 5h", key: `${k}-${ms}` });
              }
            }
            d += `${!ant || nova ? "M" : "L"}${xs(p.ms).toFixed(1)},${ys(p.percent).toFixed(1)} `;
            bolinhas.push({ x: xs(p.ms), y: ys(p.percent), color, p, label: nome, key: `${k}-${p.ms}` });
            ant = p;
          }
          linhas.push({ d, color, dashed, key: k });
        }

        // Eixo X: período longo marca meia-noite local (sem pular dia no horário de verão);
        // período curto divide em seis.
        const spanH = (hi - lo) / 3_600_000;
        let marcas: number[];
        if (spanH > 36) {
          const d0 = new Date(lo);
          d0.setHours(0, 0, 0, 0);
          const v: number[] = [];
          let cur = d0.getTime() + 86_400_000;
          while (cur <= hi && v.length < 400) {
            v.push(cur);
            const prox = new Date(cur + 26 * 3_600_000);
            prox.setHours(0, 0, 0, 0);
            cur = prox.getTime();
          }
          const passo = Math.max(1, Math.ceil((v.length * 70) / plotW));
          marcas = v.filter((_, i) => i % passo === 0);
        } else {
          marcas = Array.from({ length: 7 }, (_, i) => lo + ((hi - lo) * i) / 6);
        }
        const step = Math.max(25, Math.ceil(maxY / 4 / 25) * 25);

        return (
          <>
            <svg width={w} height={h} viewBox={`0 0 ${w} ${h}`} role="img" aria-label="Percentual dos limites ao longo do tempo" className="block">
              <YAxis w={w} plotH={plotH} step={step} max={maxY} label={(v) => `${Math.round(v)}%`} />

              {/* Limiares de alerta configurados. */}
              {thresholds.map((t) => (
                <g key={t} aria-hidden>
                  <line x1={ML} x2={w - MR} y1={ys(t)} y2={ys(t)} stroke="var(--viz-axis)" strokeDasharray="3 4" strokeWidth={1} opacity={0.55} />
                  <text x={w - MR - 2} y={ys(t) - 3} textAnchor="end" fontSize={10} fill="var(--viz-axis)">
                    {t}%
                  </text>
                </g>
              ))}

              {/* Resets: onde a janela virou. */}
              {resets.map((r) => (
                <line key={r.key} x1={r.x} x2={r.x} y1={MT} y2={MT + plotH} stroke={r.color} strokeDasharray="2 3" strokeWidth={1} opacity={0.75}>
                  <title>{r.label}</title>
                </line>
              ))}

              {linhas.map((l, i) => (
                <motion.path
                  key={l.key}
                  d={l.d}
                  fill="none"
                  stroke={l.color}
                  strokeWidth={2}
                  strokeLinejoin="round"
                  strokeLinecap="round"
                  strokeDasharray={l.dashed ? "6 4" : undefined}
                  // A linha se desenha. `pathLength` é a única propriedade de traço que anima
                  // sem recalcular layout.
                  initial={reduced || l.dashed ? false : { pathLength: 0 }}
                  animate={{ pathLength: 1 }}
                  transition={{ duration: 0.7, ease: EASE_OUT, delay: i * 0.05 }}
                />
              ))}

              {bolinhas.map((b) => (
                <circle key={b.key} cx={b.x} cy={b.y} r={2.5} fill={b.color} stroke="var(--glass-2)" strokeWidth={1.5} aria-hidden />
              ))}

              {marcas.map((ms, i) => {
                const x = xs(ms);
                const anchor = x < ML + 20 ? "start" : x > w - MR - 20 ? "end" : "middle";
                return (
                  <XLabel key={i} x={x} y={h - 8} anchor={anchor}>
                    {spanH <= 36 ? fmt.time(Math.floor(ms / 1000)) : fmt.axisLabel(Math.floor(ms / 1000), "day")}
                  </XLabel>
                );
              })}
              <Baseline w={w} y={MT + plotH} />
            </svg>

            {/* Alvo por ponto: 18x18 centrado na bolinha (o dedo de mira do mouse é generoso). */}
            <HitLayer label="Pontos do histórico de limites">
              {bolinhas.map((b) => (
                <Hit
                  key={b.key}
                  left={b.x - 9}
                  top={b.y - 9}
                  width={18}
                  height={18}
                  highlight={false}
                  label={`${b.label}: ${fmt.pctOf(b.p.percent)} em ${fmt.dayTime(Math.floor(b.p.ms / 1000))}`}
                  tip={
                    <>
                      <TipTitle>{fmt.dayTime(Math.floor(b.p.ms / 1000))}</TipTitle>
                      <TipRow color={b.color} label={b.label} value={fmt.pctOf(b.p.percent)} />
                      {b.p.resets_at && !Number.isNaN(Date.parse(b.p.resets_at)) && (
                        <TipRow label="Reset desta janela" value={fmt.when(Date.parse(b.p.resets_at))} />
                      )}
                    </>
                  }
                />
              ))}
            </HitLayer>
          </>
        );
      }}
    </VizBox>
  );
}

/* =============================================================================================
   3. Blocos de 5h
   ============================================================================================= */

/**
 * Barras dos blocos de 5h mais recentes, na cor da conta.
 *
 * **O que é novo nesta leva:** o bloco diz se a janela é REAL ou reconstruída.
 * - `anchored = true` → preenchimento cheio: o fim do bloco é o `resets_at` que a API informou
 *   (de um snapshot ou do aviso "hit your 5-hour limit" da transcrição);
 * - `anchored = false` → preenchimento **hachurado** e topo tracejado: a janela foi deduzida dos
 *   horários dos eventos, então o começo e o fim são chute.
 *
 * O bloco ativo ganha contorno forte e uma moldura tracejada até a projeção do fim do bloco.
 */
export function BlocksChart({ blocks, colorOf, nameOf }: { blocks: Block[]; colorOf: (a: string) => string; nameOf: (a: string) => string }) {
  const { reduced } = useFx();
  const uid = useId().replace(/:/g, "");

  return (
    <VizBox>
      {(w) => {
        const h = 220;
        const plotW = w - ML - MR;
        const plotH = h - MT - MB;
        const cabem = Math.min(60, Math.max(6, Math.floor(plotW / 22)));
        const bs = blocks.slice(-cabem);
        if (!bs.length) return <VizEmpty>Sem blocos de 5h no período.</VizEmpty>;

        const { step, max } = niceScale(Math.max(...bs.map((b) => Math.max(b.projected_total ?? 0, sumNew(b.sum)))), 4);
        const n = bs.length;
        const band = plotW / n;
        const bw = Math.min(40, Math.max(2, band * 0.7));
        const every = labelEvery(band, 74);
        const esc = (v: number) => (plotH * v) / max;

        return (
          <>
            <svg width={w} height={h} viewBox={`0 0 ${w} ${h}`} role="img" aria-label="Tokens novos por bloco de 5 horas" className="block">
              <defs>
                {/* Hachura da janela estimada. Uma por cor de conta seria caro: a hachura é
                    branca com opacidade e pinta por cima do preenchimento da conta. */}
                <pattern id={`hach-${uid}`} width={5} height={5} patternUnits="userSpaceOnUse" patternTransform="rotate(45)">
                  <line x1={0} y1={0} x2={0} y2={5} stroke="var(--glass-2)" strokeWidth={2.2} />
                </pattern>
              </defs>
              <YAxis w={w} plotH={plotH} step={step} max={max} label={fmt.compact} />
              {bs.map((b, i) => {
                const x0 = ML + band * i;
                const x = x0 + (band - bw) / 2;
                const cor = colorOf(b.account);
                const hh = Math.max(1, esc(sumNew(b.sum)));
                const proj = b.active && b.projected_total ? esc(b.projected_total) : 0;
                return (
                  <g key={`${b.account}-${b.start}`}>
                    {/* Moldura tracejada da projeção, atrás da barra. */}
                    {proj > hh && (
                      <rect x={x} y={MT + plotH - proj} width={bw} height={proj} fill="none" stroke={cor} strokeDasharray="4 3" strokeWidth={1.5} />
                    )}
                    <motion.rect
                      x={x}
                      width={bw}
                      fill={cor}
                      stroke={b.active ? "var(--text-1)" : "var(--glass-2)"}
                      strokeWidth={b.active ? 1.5 : 1}
                      initial={reduced ? false : { y: MT + plotH, height: 0 }}
                      animate={{ y: MT + plotH - hh, height: hh }}
                      transition={{ ...dataBar, delay: reduced ? 0 : stagger(i, 0.01, 0.2) }}
                    />
                    {/* Hachura só no bloco de janela reconstruída. */}
                    {!b.anchored && (
                      <motion.rect
                        x={x}
                        width={bw}
                        fill={`url(#hach-${uid})`}
                        opacity={0.55}
                        initial={reduced ? false : { y: MT + plotH, height: 0 }}
                        animate={{ y: MT + plotH - hh, height: hh }}
                        transition={{ ...dataBar, delay: reduced ? 0 : stagger(i, 0.01, 0.2) }}
                      />
                    )}
                    {i % every === 0 && <XLabel x={x0 + band / 2} y={h - 8}>{fmt.dayTime(b.start)}</XLabel>}
                  </g>
                );
              })}
              <Baseline w={w} y={MT + plotH} />
            </svg>

            <HitLayer label="Blocos de 5h">
              {bs.map((b, i) => (
                <Hit
                  key={`${b.account}-${b.start}`}
                  left={ML + band * i}
                  top={MT}
                  width={band}
                  height={plotH}
                  label={`Bloco de ${fmt.dayTime(b.start)}: ${fmt.compact(sumNew(b.sum))} tokens novos`}
                  tip={
                    <>
                      <TipTitle>
                        {b.active ? "Bloco ativo · " : ""}
                        {fmt.dayTime(b.start)} – {fmt.time(b.end)}
                      </TipTitle>
                      <TipRow color={colorOf(b.account)} label={nameOf(b.account)} value={fmt.compact(sumNew(b.sum))} />
                      <TipRow label="Processado (com cache)" value={fmt.compact(sumProcessed(b.sum))} />
                      <TipRow label="Requisições" value={fmt.int(b.sum.requests)} />
                      <TipRow label="Ritmo" value={`${fmt.compact(b.burn_per_min)}/min`} />
                      <TipRow label="Custo estimado" value={fmt.usd(b.sum.cost_usd)} />
                      <TipRow label="Uso" value={`${fmt.time(b.first)} → ${fmt.time(b.last)}`} />
                      {b.active && b.projected_total != null && <TipRow label="Projeção do bloco" value={fmt.compact(b.projected_total)} />}
                      <div className="my-1 border-t border-line" />
                      <div className="text-2xs text-muted">
                        {b.anchored
                          ? b.source === "hit"
                            ? "Janela real, ancorada no aviso de limite da transcrição."
                            : "Janela real, ancorada no reset que a API informou."
                          : "Janela reconstruída pelos horários dos eventos (estimativa): o começo e o fim são aproximados."}
                      </div>
                    </>
                  }
                />
              ))}
            </HitLayer>

            <div className="mt-1.5 flex flex-wrap items-center gap-x-4 gap-y-1 text-2xs text-muted">
              <span className="inline-flex items-center gap-1.5">
                <span className="h-2.5 w-4 rounded-[2px] bg-cat-1" aria-hidden /> janela real (reset informado)
              </span>
              <span className="inline-flex items-center gap-1.5">
                {/* Amostra da hachura em HTML: faixas a 45° na cor do vidro sobre a cor da série. */}
                <span
                  className="h-2.5 w-4 rounded-[2px] bg-cat-1"
                  style={{
                    backgroundImage:
                      "repeating-linear-gradient(45deg, var(--glass-2) 0 2px, transparent 2px 5px)",
                  }}
                  aria-hidden
                />{" "}
                janela reconstruída (estimativa)
              </span>
              <span className="inline-flex items-center gap-1.5">
                <span className="h-2.5 w-4 rounded-[2px] border border-dashed border-fg-2" aria-hidden /> projeção do bloco ativo
              </span>
            </div>
          </>
        );
      }}
    </VizBox>
  );
}

/* =============================================================================================
   4. Heatmap dia × hora
   ============================================================================================= */

/**
 * Degraus da escala sequencial, do mais fraco ao mais forte, em % de `--cat-1`.
 *
 * **Estes números saíram de medição, não de gosto.** A primeira versão ia de 18% a 100% em sete
 * degraus, e o resultado medido foi que o degrau mais fraco dava **1,15:1 contra a célula vazia**
 * — ou seja, uma hora com pouco uso ficava indistinguível de uma hora sem uso nenhum, em todos
 * os sete temas. O piso que ainda passa 3:1 contra o cartão é 59% (o tema claro é o mais
 * exigente), então a rampa foi reduzida a cinco degraus de 61% a 100%. Medido assim:
 *
 *   contra o cartão      ≥ 3,16:1   (exigência de elemento de gráfico)
 *   contra a célula vazia ≥ 2,53:1  (dá para ver que ali houve uso)
 *   entre degraus         ≥ 1,16:1  (dá para distinguir um degrau do vizinho)
 *
 * Cinco degraus em vez de sete é consequência: comprimir sete numa faixa que começa em 61%
 * deixaria degraus vizinhos a 1,09:1, que ninguém diferencia. O número exato de cada célula está
 * na dica, que é onde a precisão realmente importa.
 */
const HEAT_LEVELS = [61, 71, 80, 90, 100];

/**
 * Cor de um nível do heatmap.
 *
 * A escala é de UM tom só (`--cat-1`), misturado com a superfície **opaca** do cartão
 * (`--surface-2`) e não com `transparent`: misturar com transparente deixaria o vidro (e o papel
 * de parede do usuário) aparecer através da célula, e aí o contraste medido aqui não valeria
 * nada — ele dependeria da foto que a pessoa pôs na área de trabalho.
 */
function heatColor(level: number): string {
  const p = HEAT_LEVELS[Math.min(HEAT_LEVELS.length, Math.max(1, level)) - 1] ?? 100;
  return `color-mix(in srgb, var(--cat-1) ${p}%, var(--surface-2))`;
}

/** Dia da semana (linhas, seg a dom) × hora (colunas). */
export function Heatmap({ data }: { data: number[][] }) {
  const { reduced } = useFx();
  return (
    <>
      <VizBox>
        {(w) => {
          const vazio = data.length !== 7 || data.every((r) => r.every((v) => v === 0));
          if (vazio) return <VizEmpty>Sem uso no período.</VizEmpty>;
          const left = 40;
          const cw = Math.max(8, (w - left - 8) / 24);
          const ch = 22;
          const top = 18;
          const h = top + ch * 7 + 4;
          const max = Math.max(1, ...data.flat());

          const celulas = data.flatMap((row, d) =>
            row.map((v, hr) => {
              // Raiz quadrada: a distribuição é muito assimétrica (poucas horas de pico), e numa
              // escala linear o dia inteiro ficaria no degrau mais baixo.
              const n = HEAT_LEVELS.length;
              const level = v === 0 ? 0 : Math.min(n, Math.max(1, Math.ceil(Math.sqrt(v / max) * n)));
              return { d, hr, v, level, x: left + cw * hr, y: top + ch * d };
            }),
          );

          return (
            <>
              <svg width={w} height={h} viewBox={`0 0 ${w} ${h}`} role="img" aria-label="Uso por dia da semana e hora" className="block">
                {Array.from({ length: 8 }, (_, i) => i * 3).map((hr) => (
                  <XLabel key={hr} x={left + cw * hr + cw / 2} y={12}>
                    {hr}h
                  </XLabel>
                ))}
                {fmt.DIAS_SEG.map((nome, d) => (
                  <text key={nome} x={left - 8} y={top + ch * d + ch / 2 + 4} textAnchor="end" fontSize={11} fill="var(--viz-axis)" aria-hidden>
                    {nome}
                  </text>
                ))}
                {celulas.map((c) => (
                  <motion.rect
                    key={`${c.d}-${c.hr}`}
                    x={c.x + 1}
                    y={c.y + 1}
                    width={Math.max(1, cw - 2)}
                    height={ch - 2}
                    rx={3}
                    fill={c.level === 0 ? "var(--track)" : heatColor(c.level)}
                    initial={reduced ? false : { opacity: 0 }}
                    animate={{ opacity: 1 }}
                    transition={{ duration: 0.3, ease: EASE_OUT, delay: reduced ? 0 : stagger(c.hr + c.d * 2, 0.008, 0.3) }}
                  />
                ))}
              </svg>
              <HitLayer label="Uso por dia e hora" cols={24}>
                {celulas.map((c) => (
                  <Hit
                    key={`${c.d}-${c.hr}`}
                    left={c.x + 1}
                    top={c.y + 1}
                    width={Math.max(1, cw - 2)}
                    height={ch - 2}
                    highlight={false}
                    label={`${fmt.DIAS_SEG[c.d]} ${String(c.hr).padStart(2, "0")}h: ${fmt.compact(c.v)} tokens novos`}
                    tip={
                      <>
                        <TipTitle>{`${fmt.DIAS_SEG[c.d]} · ${String(c.hr).padStart(2, "0")}:00–${String(c.hr).padStart(2, "0")}:59`}</TipTitle>
                        <TipRow color={c.level === 0 ? "var(--track)" : heatColor(c.level)} label="Tokens novos" value={fmt.compact(c.v)} />
                        <TipRow label="Exato" value={fmt.int(c.v)} />
                      </>
                    }
                  />
                ))}
              </HitLayer>
            </>
          );
        }}
      </VizBox>
      {/* Legenda da escala: sem ela o degrau de cor não tem significado. */}
      <div className="mt-1.5 flex items-center justify-end gap-1 text-2xs text-muted">
        menos
        {HEAT_LEVELS.map((_, i) => (
          <span key={i} className="inline-block h-2.5 w-4 rounded-[2px]" style={{ background: heatColor(i + 1) }} aria-hidden />
        ))}
        mais
      </div>
    </>
  );
}

/* =============================================================================================
   5. Barra proporcional de linha de tabela
   ============================================================================================= */

/**
 * Barrinha de proporção usada nas tabelas ranqueadas.
 *
 * Fica aqui (e não em `components/Meter.tsx`) porque é um detalhe de visualização de tabela, não
 * um indicador de limite: não tem semântica de 0–100 nem cor de faixa. **Sem `backdrop-filter`**
 * — é uma por linha, numa tabela rolável.
 */
export function RankBar({ percent, color, delay = 0 }: { percent: number; color?: string; delay?: number }) {
  const reduce = useReducedMotion();
  const v = Math.min(100, Math.max(0, percent));
  return (
    <div className="mt-1 h-[3px] w-full overflow-hidden rounded-full bg-track" aria-hidden>
      <motion.div
        className="h-full rounded-full"
        style={{ background: color ?? "var(--acc-text)" }}
        initial={reduce ? false : { width: 0 }}
        animate={{ width: `${v}%` }}
        transition={{ ...dataBar, delay: reduce ? 0 : delay }}
      />
    </div>
  );
}

/**
 * Anel de progresso (usado no destaque do `metrics_plan`).
 *
 * `strokeDashoffset` é a forma clássica de desenhar arco sem recalcular o `path`: o traço tem o
 * comprimento do círculo e o deslocamento esconde o que falta.
 */
export function Ring({
  percent,
  size = 96,
  thickness = 9,
  color = "var(--acc-text)",
  children,
}: {
  percent: number;
  size?: number;
  thickness?: number;
  color?: string;
  children?: ReactNode;
}) {
  const reduce = useReducedMotion();
  const v = Math.min(100, Math.max(0, percent));
  const r = (size - thickness) / 2;
  const c = 2 * Math.PI * r;
  const [montado, setMontado] = useState(reduce);
  // Um quadro depois da montagem para a mola ter de onde sair (do zero até o valor).
  useLayoutEffect(() => setMontado(true), []);

  return (
    <div className="relative shrink-0" style={{ width: size, height: size }}>
      <svg width={size} height={size} viewBox={`0 0 ${size} ${size}`} className="block -rotate-90" aria-hidden>
        <circle cx={size / 2} cy={size / 2} r={r} fill="none" stroke="var(--track)" strokeWidth={thickness} />
        <motion.circle
          cx={size / 2}
          cy={size / 2}
          r={r}
          fill="none"
          stroke={color}
          strokeWidth={thickness}
          strokeLinecap="round"
          strokeDasharray={c}
          initial={false}
          animate={{ strokeDashoffset: c * (1 - (montado ? v : 0) / 100) }}
          transition={dataBar}
        />
      </svg>
      <div className="absolute inset-0 flex flex-col items-center justify-center text-center">{children}</div>
    </div>
  );
}
