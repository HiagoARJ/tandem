/**
 * Botões do design system.
 *
 * Escolhas de propósito:
 * - `motion.button` + `whileTap`: o botão **afunda ao clicar**, com mola. É mais fiel que uma
 *   transição CSS, e interrompe bem num clique rápido seguido.
 * - transição restrita (`transition-[background-color,color,filter,opacity,border-color]`), nunca
 *   `transition-all`: `all` animaria também `transform`, e aí a mola do `whileTap` briga com a
 *   transição CSS.
 * - `lustre` nas variantes de vidro: o reflexo acompanha o cursor (ver `stores/theme.ts`).
 * - glow na cor do próprio botão (`shadow-[0_6px_18px_-8px_...]`), nunca sombra preta: é isso
 *   que faz o botão primário parecer aceso.
 * - estados sempre desenhados: hover, `:active` (pela mola), `:focus-visible` (anel global),
 *   `disabled` (opacidade 50% + cursor) e `loading` (ícone girando, botão travado).
 */

import { motion, type HTMLMotionProps } from "motion/react";
import { Loader2, type LucideIcon } from "lucide-react";
import { forwardRef, type ReactNode } from "react";
import { cn } from "../lib/cn";
import { tap, tapIcon } from "../lib/motion";

export type ButtonVariant = "primary" | "glass" | "ghost" | "danger" | "outline" | "accent";
export type ButtonSize = "xs" | "sm" | "md" | "lg";

export interface ButtonProps extends Omit<HTMLMotionProps<"button">, "children"> {
  variant?: ButtonVariant;
  size?: ButtonSize;
  icon?: LucideIcon;
  iconRight?: LucideIcon;
  loading?: boolean;
  children?: ReactNode;
}

const VARIANTS: Record<ButtonVariant, string> = {
  /** Ação principal da tela. Um por tela. */
  primary: "bg-accent text-accent-fg hover:brightness-110 shadow-[0_6px_18px_-8px_var(--accent)]",
  /** Ação secundária em cima de vidro: uma placa de vidro mais clara. */
  glass: "lustre bg-surface-2 text-fg border border-line hover:border-line-strong hover:bg-surface-3",
  /** Ação discreta, em barra de ferramentas e linha de lista. */
  ghost: "text-fg-2 hover:text-fg hover:bg-row-hover",
  danger: "bg-danger text-on-semantic hover:brightness-110 shadow-[0_6px_18px_-8px_var(--danger)]",
  outline: "border border-line-strong text-fg hover:bg-row-hover",
  /** Usa o acento da CONTA (`--acc`), não o do tema. Para ação dentro do contexto de uma conta. */
  accent: "bg-acc-soft text-acc-text border border-acc-line hover:bg-acc-soft hover:brightness-125",
};

const SIZES: Record<ButtonSize, string> = {
  xs: "h-6 px-2 text-xs gap-1 rounded-sm",
  sm: "h-8 px-3 text-sm gap-1.5 rounded-sm",
  md: "h-9 px-4 text-base gap-2 rounded-md",
  lg: "h-11 px-6 text-lg gap-2.5 rounded-lg font-semibold",
};

/** Tamanho do ícone por tamanho de botão (afinado ao texto, não múltiplo de 4). */
const ICON: Record<ButtonSize, number> = { xs: 12, sm: 14, md: 16, lg: 18 };

export const Button = forwardRef<HTMLButtonElement, ButtonProps>(function Button(
  { variant = "glass", size = "md", icon: Icon, iconRight: IconRight, loading, disabled, className, children, ...rest },
  ref,
) {
  const sz = ICON[size];
  const travado = disabled || loading;
  return (
    <motion.button
      ref={ref}
      type="button"
      whileTap={travado ? undefined : tap}
      disabled={travado}
      aria-busy={loading || undefined}
      className={cn(
        "inline-flex shrink-0 cursor-pointer items-center justify-center font-medium whitespace-nowrap select-none",
        "transition-[background-color,color,filter,opacity,border-color] disabled:cursor-not-allowed disabled:opacity-50",
        VARIANTS[variant],
        SIZES[size],
        className,
      )}
      {...rest}
    >
      {loading ? <Loader2 size={sz} className="shrink-0 animate-spin" /> : Icon ? <Icon size={sz} className="shrink-0" /> : null}
      {children}
      {IconRight && !loading ? <IconRight size={sz} className="shrink-0" /> : null}
    </motion.button>
  );
});

/**
 * Botão só de ícone. `label` é obrigatório: vira `aria-label` e `title`, porque um botão sem
 * texto sem rótulo é invisível para leitor de tela.
 */
export function IconButton({
  icon: Icon,
  label,
  className,
  size = 30,
  tone = "ghost",
  ...rest
}: { icon: LucideIcon; label: string; size?: number; tone?: "ghost" | "danger" | "accent" } & Omit<HTMLMotionProps<"button">, "children">) {
  const tones = {
    ghost: "text-fg-2 hover:bg-row-hover hover:text-fg",
    danger: "text-danger-text hover:bg-danger-soft",
    accent: "text-acc-text hover:bg-acc-soft",
  };
  return (
    <motion.button
      type="button"
      aria-label={label}
      title={label}
      whileTap={tapIcon}
      className={cn(
        "inline-flex shrink-0 cursor-pointer items-center justify-center rounded-md transition-colors disabled:cursor-not-allowed disabled:opacity-40",
        tones[tone],
        className,
      )}
      style={{ width: size, height: size }}
      {...rest}
    >
      {/* Metade da caixa: é a proporção que o app de referência usa e que alinha com o texto. */}
      <Icon size={Math.round(size * 0.5)} />
    </motion.button>
  );
}
