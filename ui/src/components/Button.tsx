/**
 * Botões do design system.
 *
 * ===== HIERARQUIA (use nesta ordem de ênfase) =====
 *
 * | variante         | quando                                              | leitura           |
 * |------------------|-----------------------------------------------------|-------------------|
 * | `primary`        | A ação da tela. **Uma por tela.**                   | cheia, acesa      |
 * | `secondary`      | Ação de apoio importante. É o PADRÃO.               | placa com borda   |
 * | `subtle`         | Ação secundária em grupo longo (3+ botões em linha) | borda fina        |
 * | `ghost`          | Só dentro de lista/barra densa, ou com ícone só     | sem borda         |
 * | `danger`         | Confirmação destrutiva (dentro de um diálogo)       | cheia, vermelha   |
 * | `danger-outline` | Entrada para uma ação destrutiva (abre a confirmação)| borda vermelha   |
 * | `accent`         | Ação dentro do contexto de uma conta (usa `--acc`)  | tingida da conta  |
 *
 * **Regra que o retorno do usuário gerou:** nunca use `ghost` para uma ação de cartão. Sem borda
 * e sem fundo, "Editar"/"Remover" eram lidos como rótulo, não como botão. `ghost` é só para
 * botão de ícone e para ação dentro de uma linha de lista, onde o hover já dá a afordância.
 *
 * ===== O QUE JÁ VEM PRONTO =====
 * - **mola no hover e no clique**: sobe 1px no hover e afunda no clique, com mola do Framer (não
 *   transição linear). Interrompe bem em clique repetido.
 * - transição CSS **restrita** (`background-color,color,filter,opacity,border-color`), nunca
 *   `transition-all`: `all` animaria `transform` e brigaria com a mola.
 * - `lustre` nas variantes de placa: o reflexo acompanha o cursor (ver `stores/theme.ts`).
 * - glow na cor do próprio botão (`shadow-[0_6px_18px_-8px_...]`), nunca sombra preta.
 * - estados desenhados: hover, pressionado (mola), `:focus-visible` (anel global do `styles.css`),
 *   `disabled` (50% + cursor) e `loading` (ícone girando e botão travado).
 * - altura, raio, espaçamento e tamanho de ícone saem da tabela `SIZES`/`ICON` — não escreva
 *   `h-8 px-3` à mão num botão.
 */

import { motion, type HTMLMotionProps } from "motion/react";
import { Loader2, type LucideIcon } from "lucide-react";
import { forwardRef, type ReactNode } from "react";
import { cn } from "../lib/cn";
import { snappy, tap, tapIcon } from "../lib/motion";

export type ButtonVariant = "primary" | "secondary" | "subtle" | "ghost" | "danger" | "danger-outline" | "accent";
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
  primary: "lustre bg-accent text-accent-fg border border-transparent hover:brightness-110 shadow-[0_6px_18px_-8px_var(--accent)]",
  secondary: "lustre bg-surface-3 text-fg border border-line-strong hover:bg-surface-4 hover:border-line-strong",
  subtle: "bg-transparent text-fg-2 border border-line hover:bg-row-hover hover:text-fg hover:border-line-strong",
  ghost: "bg-transparent text-fg-2 border border-transparent hover:bg-row-hover hover:text-fg",
  danger: "lustre bg-danger text-on-semantic border border-transparent hover:brightness-110 shadow-[0_6px_18px_-8px_var(--danger)]",
  "danger-outline": "bg-transparent text-danger-text border border-danger-text/45 hover:bg-danger-soft hover:border-danger-text/70",
  accent: "bg-acc-soft text-acc-text border border-acc-line hover:brightness-125",
};

/** Altura, respiro, texto, raio e espaço entre ícone e rótulo, por tamanho. */
const SIZES: Record<ButtonSize, string> = {
  xs: "h-6 px-2 text-xs gap-1 rounded-sm",
  sm: "h-8 px-3 text-sm gap-1.5 rounded-md",
  md: "h-9 px-3.5 text-base gap-2 rounded-md",
  lg: "h-11 px-6 text-lg gap-2.5 rounded-lg font-semibold",
};

/** Tamanho do ícone por tamanho de botão (afinado ao texto, não múltiplo de 4). */
const ICON: Record<ButtonSize, number> = { xs: 12, sm: 14, md: 15, lg: 18 };

export const Button = forwardRef<HTMLButtonElement, ButtonProps>(function Button(
  { variant = "secondary", size = "md", icon: Icon, iconRight: IconRight, loading, disabled, className, children, ...rest },
  ref,
) {
  const sz = ICON[size];
  const travado = disabled || loading;
  return (
    <motion.button
      ref={ref}
      type="button"
      // Mola, não curva: o botão sobe no hover e afunda no clique, e os dois se interrompem.
      whileHover={travado ? undefined : { y: -1 }}
      whileTap={travado ? undefined : tap}
      transition={snappy}
      disabled={travado}
      aria-busy={loading || undefined}
      className={cn(
        // `ui-btn` e `ui-btn-<variante>`: ganchos estáveis e SEM estilo próprio, para os temas da
        // coleção (themes-scenes.css) darem o jeito deles ao botão sem mexer nos demais temas.
        `ui-btn ui-btn-${variant}`,
        "inline-flex shrink-0 cursor-pointer items-center justify-center font-medium whitespace-nowrap select-none",
        "transition-[background-color,color,filter,opacity,border-color] disabled:cursor-not-allowed disabled:opacity-50 disabled:shadow-none",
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
 * texto e sem rótulo é invisível para leitor de tela. Para rótulo rico, envolva com `<Tooltip>`.
 */
export function IconButton({
  icon: Icon,
  label,
  className,
  size = 30,
  tone = "ghost",
  ...rest
}: { icon: LucideIcon; label: string; size?: number; tone?: "ghost" | "outline" | "danger" | "accent" } & Omit<HTMLMotionProps<"button">, "children">) {
  const tones = {
    ghost: "text-fg-2 hover:bg-row-hover hover:text-fg border border-transparent",
    outline: "text-fg-2 border border-line hover:bg-row-hover hover:text-fg hover:border-line-strong",
    danger: "text-danger-text hover:bg-danger-soft border border-transparent",
    accent: "text-acc-text hover:bg-acc-soft border border-transparent",
  };
  return (
    <motion.button
      type="button"
      aria-label={label}
      title={label}
      whileHover={{ y: -1 }}
      whileTap={tapIcon}
      transition={snappy}
      className={cn(
        "inline-flex shrink-0 cursor-pointer items-center justify-center rounded-md transition-colors disabled:cursor-not-allowed disabled:opacity-40",
        tones[tone],
        className,
      )}
      style={{ width: size, height: size }}
      {...rest}
    >
      {/* Metade da caixa: é a proporção que alinha o ícone com o texto ao lado. */}
      <Icon size={Math.round(size * 0.5)} />
    </motion.button>
  );
}

/** Linha de ações de um cartão: separador em cima e espaçamento consistente. */
export function ButtonRow({ children, className }: { children: ReactNode; className?: string }) {
  return <div className={cn("flex flex-wrap items-center gap-2", className)}>{children}</div>;
}
