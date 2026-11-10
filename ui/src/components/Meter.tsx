/**
 * Indicadores de valor: barra de progresso, mini-barras de limite e número que conta.
 *
 * A barra é a **única** exceção à regra "anime só transform e opacity": animar `width` de um
 * elemento só, com mola lenta, custa barato e `scaleX` deformaria a borda arredondada.
 */

import { animate, motion, useMotionValue, useReducedMotion } from "motion/react";
import { TriangleAlert } from "lucide-react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { cn } from "../lib/cn";
import { dataBar, EASE_OUT } from "../lib/motion";
import { ageMs, formatBytes, formatNumber, levelColor, pct, resetIn } from "../lib/format";
import { limitWindow, type Limits } from "../lib/types";
import { Tooltip } from "./Tooltip";

/* ---------------------------------------------------------------------------------------------
   Barra
   --------------------------------------------------------------------------------------------- */

/**
 * Barra horizontal de 0 a 100. A cor sai da faixa de uso (verde/âmbar/vermelho) quando
 * `color` não é passada.
 */
export function Meter({
  percent,
  color,
  height = 6,
  className,
  label,
  animated = true,
}: {
  percent: number;
  color?: string;
  height?: number;
  /** Largura: **obrigatória** por utilidade (`w-full`, `w-[52px]`, `flex-1`). O componente não
   *  tem largura própria, para não brigar com a classe de quem usa. */
  className?: string;
  label?: string;
  animated?: boolean;
}) {
  const v = Math.max(0, Math.min(100, percent));
  const cor = color ?? levelColor(v);
  return (
    <div
      className={cn("overflow-hidden rounded-full bg-track", className)}
      style={{ height }}
      role="meter"
      aria-valuenow={Math.round(v)}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-label={label}
    >
      <motion.div
        className="h-full rounded-full"
        style={{ background: cor }}
        initial={animated ? { width: 0 } : false}
        animate={{ width: `${v}%` }}
        transition={dataBar}
      />
    </div>
  );
}

/* ---------------------------------------------------------------------------------------------
   Número que conta
   --------------------------------------------------------------------------------------------- */

/**
 * Conta do valor anterior até o novo. `useReducedMotion` é respeitado aqui também (além do
 * `MotionConfig` global), porque o valor é escrito em `setState`, não em estilo.
 */
export function AnimatedNumber({
  value,
  format = (n) => formatNumber(Math.round(n)),
  duration = 0.7,
  className,
}: {
  value: number;
  format?: (n: number) => string;
  duration?: number;
  className?: string;
}) {
  const reduce = useReducedMotion();
  const mv = useMotionValue(0);
  const fmt = useRef(format);
  fmt.current = format;
  const [texto, setTexto] = useState(() => format(reduce ? value : 0));

  useEffect(() => {
    if (reduce) {
      mv.set(value);
      setTexto(fmt.current(value));
      return;
    }
    const c = animate(mv, value, { duration, ease: EASE_OUT, onUpdate: (v) => setTexto(fmt.current(v)) });
    return () => c.stop();
  }, [value, duration, reduce, mv]);

  // `tabular` evita o número "pular" de largura a cada quadro.
  return <span className={cn("tabular", className)}>{texto}</span>;
}

export function AnimatedBytes({ value, className }: { value: number; className?: string }) {
  return <AnimatedNumber value={value} format={formatBytes} className={className} />;
}

/* ---------------------------------------------------------------------------------------------
   Mini-barras de limite
   --------------------------------------------------------------------------------------------- */

/** Uma mini-barra: rótulo curto, barra e percentual. */
function MiniLimit({ short, percent, tip }: { short: string; percent: number; tip: ReactNode }) {
  return (
    <Tooltip content={tip}>
      <span className="inline-flex items-center gap-1.5 text-xs">
        <span className="text-muted">{short}</span>
        <Meter percent={percent} className="w-[54px] shrink-0" height={5} label={short} />
        <span className="tabular min-w-[30px]" style={{ color: percent >= 75 ? levelColor(percent) : undefined }}>
          {pct(percent)}
        </span>
      </span>
    </Tooltip>
  );
}

/** Conta sem nenhuma medição de limite ainda (nem cache do CLI, nem evento ao vivo). */
function SemMedicao() {
  return (
    <Tooltip content="Ainda não há medição de limite desta conta. Ela aparece depois da primeira resposta numa conversa desta conta.">
      <span className="text-xs text-muted">limite ainda não medido</span>
    </Tooltip>
  );
}

/**
 * Mini-barras 5h / semanal a partir do `Limits` do cache do CLI (cartão de conta, tela inicial).
 *
 * A barra de status usa a versão rica do painel de consumo (com projeção e dado ao vivo); este
 * componente é o caminho simples, que não depende do módulo de métricas.
 */
export function MiniLimits({ limits, className }: { limits: Limits | null | undefined; className?: string }) {
  if (!limits) return <SemMedicao />;
  if (limits.other_identity) {
    return (
      <Tooltip content="O cache de limites é de outra conta. Abra uma conversa nesta conta para atualizar.">
        <span className="inline-flex items-center gap-1 text-xs text-warn-text">
          <TriangleAlert size={11} strokeWidth={2.5} />
          limites: cache de outra conta
        </span>
      </Tooltip>
    );
  }
  // `flatMap` em vez de `filter`: com `filter` o TypeScript não sabe que a janela deixou de ser
  // `undefined`, e um predicado de tipo aqui brigaria com o `as const`.
  const itens = (
    [
      { short: "5h", w: limitWindow(limits, "five_hour") },
      { short: "sem", w: limitWindow(limits, "seven_day") },
    ] as const
  ).flatMap((x) => (x.w ? [{ short: x.short, w: x.w }] : []));
  if (!itens.length) return <SemMedicao />;
  const idade = ageMs(limits.fetched_ms);
  return (
    <span className={cn("inline-flex items-center gap-3", className)}>
      {itens.map(({ short, w }) => (
        <MiniLimit key={w.kind} short={short} percent={w.percent} tip={`${w.label}: ${pct(w.percent)}\n${resetIn(w.resets_at)}\natualizado ${idade}`} />
      ))}
    </span>
  );
}

/**
 * Linha de limite completa (tela de Contas): rótulo, percentual, barra e observação.
 *
 * O rótulo fica em CIMA da barra, não ao lado: rótulos como "Semanal (todos os modelos)" não
 * cabiam numa coluna fixa e eram cortados no meio. Em cima, a linha inteira é dele.
 */
export function LimitRow({ label, percent, hint, warn }: { label: string; percent: number; hint?: ReactNode; warn?: boolean }) {
  return (
    <div className="flex flex-col gap-1">
      <div className="flex items-baseline justify-between gap-3 text-sm">
        <span className={cn("min-w-0", warn ? "text-warn-text" : "text-fg-2")}>{label}</span>
        <span className="tabular shrink-0" style={{ color: percent >= 75 ? levelColor(percent) : undefined }}>
          {pct(percent)}
        </span>
      </div>
      <Meter percent={percent} label={label} className="w-full" />
      {hint && <span className="text-xs text-muted">{hint}</span>}
    </div>
  );
}
