/**
 * Selo, bolinha de conta e indicadores pequenos.
 *
 * `tone="acc"` usa a cor da CONTA (`--acc`, herdada do contêiner); os outros tons usam os
 * semânticos do tema. Em todos os casos o texto é o token `*-text`, que passa 4.5:1.
 */

import type { LucideIcon } from "lucide-react";
import type { CSSProperties, ReactNode } from "react";
import { cn } from "../lib/cn";

export type Tone = "neutral" | "accent" | "acc" | "ok" | "warn" | "danger" | "info";

const TONES: Record<Tone, string> = {
  neutral: "bg-surface-3 text-fg-2 border-line",
  accent: "bg-accent-soft text-accent-text border-transparent",
  acc: "bg-acc-soft text-acc-text border-transparent",
  ok: "bg-ok-soft text-ok-text border-transparent",
  warn: "bg-warn-soft text-warn-text border-transparent",
  danger: "bg-danger-soft text-danger-text border-transparent",
  info: "bg-info-soft text-info-text border-transparent",
};

export function Badge({
  tone = "neutral",
  icon: Icon,
  children,
  className,
  title,
}: {
  tone?: Tone;
  icon?: LucideIcon;
  children: ReactNode;
  className?: string;
  title?: string;
}) {
  return (
    <span
      title={title}
      className={cn(
        "inline-flex h-[18px] shrink-0 items-center gap-1 rounded-xs border px-1.5 text-2xs font-medium whitespace-nowrap",
        TONES[tone],
        className,
      )}
    >
      {/* Ícone pequeno pede traço mais grosso, senão desaparece. */}
      {Icon && <Icon size={11} strokeWidth={2.5} className="shrink-0" />}
      {children}
    </span>
  );
}

/** Contador (número de conversas, de prompts). Alinhado com `tabular-nums`. */
export function Counter({ children, title, className }: { children: ReactNode; title?: string; className?: string }) {
  return (
    <span
      title={title}
      className={cn("tabular inline-flex h-[18px] min-w-[20px] items-center justify-center rounded-xs bg-surface-3 px-1 text-2xs text-muted", className)}
    >
      {children}
    </span>
  );
}

/**
 * Bolinha com a cor da conta.
 *
 * `pulse` liga o batimento (a conta está gerando). A cor vem da prop, não de `--acc`, porque a
 * bolinha aparece em listas onde cada linha é de uma conta diferente.
 */
export function Dot({ color, size = 9, pulse, className, title }: { color: string; size?: number; pulse?: boolean; className?: string; title?: string }) {
  return (
    <span
      title={title}
      aria-hidden
      className={cn("inline-block shrink-0 rounded-full", pulse && "pulse-dot", className)}
      style={{ background: color, width: size, height: size }}
    />
  );
}

/** Bolinha com halo na mesma cor: o "aceso" das contas na barra de status. */
export function GlowDot({ color, size = 9, className }: { color: string; size?: number; className?: string }) {
  return (
    <span
      aria-hidden
      className={cn("inline-block shrink-0 rounded-full", className)}
      style={{ background: color, width: size, height: size, boxShadow: `0 0 8px -1px ${color}` } as CSSProperties}
    />
  );
}
