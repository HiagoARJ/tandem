/**
 * Campos e controles: interruptor, caixa de seleção, segmentado, busca, texto, área de texto,
 * seletor e cor.
 *
 * Padrões do design system aplicados aqui:
 * - fundo `surface-2` (sólido) dentro de um painel já envidraçado — vidro sobre vidro em campo
 *   pequeno só suja o texto, e `backdrop-filter` em campo de formulário é desperdício;
 * - borda que acende no foco (`focus-within:border-accent-text`) + a borda com gradiente animado
 *   (`gborder`) nos campos principais;
 * - o indicador que desliza (interruptor, segmentado) usa `layout`/`layoutId` do Framer, que é a
 *   transição de elemento compartilhado: um elemento só, que viaja.
 */

import { motion } from "motion/react";
import { Check, Minus, Search, X, type LucideIcon } from "lucide-react";
import { useId, type InputHTMLAttributes, type KeyboardEvent, type ReactNode, type TextareaHTMLAttributes } from "react";
import { cn } from "../lib/cn";
import { quick, slide, snappy } from "../lib/motion";

/* ---------------------------------------------------------------------------------------------
   Interruptor
   --------------------------------------------------------------------------------------------- */

export function Switch({
  checked,
  onChange,
  label,
  description,
  disabled,
  className,
}: {
  checked: boolean;
  onChange: (v: boolean) => void;
  label?: ReactNode;
  description?: ReactNode;
  disabled?: boolean;
  className?: string;
}) {
  const id = useId();
  return (
    <div className={cn("flex items-center gap-3", disabled && "opacity-50", className)}>
      <button
        id={id}
        type="button"
        role="switch"
        aria-checked={checked}
        disabled={disabled}
        onClick={() => onChange(!checked)}
        className={cn(
          "relative inline-flex h-[22px] w-[40px] shrink-0 items-center rounded-full border transition-colors",
          checked ? "border-transparent bg-accent" : "border-line-strong bg-surface-3",
        )}
      >
        {/* `layout` faz a bolinha DESLIZAR entre as duas margens, em vez de pular. */}
        <motion.span layout transition={snappy} className={cn("block h-4 w-4 rounded-full bg-white shadow-e1", checked ? "ml-[20px]" : "ml-[3px]")} />
      </button>
      {(label || description) && (
        <label htmlFor={id} className="min-w-0 cursor-pointer select-none">
          {label && <div className="text-base text-fg">{label}</div>}
          {description && <div className="text-xs text-muted">{description}</div>}
        </label>
      )}
    </div>
  );
}

/* ---------------------------------------------------------------------------------------------
   Caixa de seleção
   --------------------------------------------------------------------------------------------- */

export function Checkbox({
  checked,
  indeterminate,
  onChange,
  label,
  disabled,
  className,
}: {
  checked: boolean;
  indeterminate?: boolean;
  onChange: (v: boolean) => void;
  label?: ReactNode;
  disabled?: boolean;
  className?: string;
}) {
  const on = checked || !!indeterminate;
  return (
    <label className={cn("inline-flex cursor-pointer items-center gap-2 select-none", disabled && "cursor-not-allowed opacity-50", className)}>
      <button
        type="button"
        role="checkbox"
        aria-checked={indeterminate ? "mixed" : checked}
        disabled={disabled}
        onClick={(e) => {
          e.preventDefault();
          onChange(!checked);
        }}
        className={cn(
          "flex h-[17px] w-[17px] shrink-0 items-center justify-center rounded-xs border transition-colors",
          on ? "border-accent bg-accent text-accent-fg" : "border-line-strong bg-surface-2 hover:border-accent-text",
        )}
      >
        <motion.span initial={false} animate={{ scale: on ? 1 : 0.4, opacity: on ? 1 : 0 }} transition={quick} className="flex">
          {indeterminate ? <Minus size={11} strokeWidth={3} /> : <Check size={11} strokeWidth={3} />}
        </motion.span>
      </button>
      {label && <span className="text-sm text-fg-2">{label}</span>}
    </label>
  );
}

/* ---------------------------------------------------------------------------------------------
   Segmentado
   --------------------------------------------------------------------------------------------- */

export interface SegmentOption<T extends string> {
  value: T;
  label: ReactNode;
  icon?: LucideIcon;
  title?: string;
}

/**
 * Grupo de opções exclusivas. A pílula ativa é um `layoutId`, então ela **desliza** de uma opção
 * para a outra, e não aparece do nada no lugar novo.
 */
export function Segmented<T extends string>({
  value,
  onChange,
  options,
  size = "md",
  className,
  ariaLabel,
}: {
  value: T;
  onChange: (v: T) => void;
  options: SegmentOption<T>[];
  size?: "sm" | "md";
  className?: string;
  ariaLabel?: string;
}) {
  const gid = useId();
  // Padrão ARIA de grupo de rádio: o grupo é UMA parada de Tab (a opção marcada) e as setas
  // trocam a opção. Antes cada opção era uma parada — só a barra de filtros do Consumo dava 16.
  const temAtivo = options.some((o) => o.value === value);
  const onKey = (e: KeyboardEvent<HTMLDivElement>) => {
    const i = options.findIndex((o) => o.value === value);
    const n = options.length;
    const destino =
      e.key === "ArrowRight" || e.key === "ArrowDown"
        ? (i + 1) % n
        : e.key === "ArrowLeft" || e.key === "ArrowUp"
          ? (i - 1 + n) % n
          : e.key === "Home"
            ? 0
            : e.key === "End"
              ? n - 1
              : -1;
    if (destino < 0 || !options[destino]) return;
    e.preventDefault();
    onChange(options[destino].value);
    const botoes = e.currentTarget.querySelectorAll<HTMLElement>("[role=radio]");
    botoes[destino]?.focus();
  };
  return (
    <div role="radiogroup" aria-label={ariaLabel} onKeyDown={onKey} className={cn("inline-flex rounded-md border border-line bg-surface-2 p-0.5", className)}>
      {options.map((o, idx) => {
        const ativo = o.value === value;
        const Icon = o.icon;
        return (
          <button
            key={o.value}
            type="button"
            role="radio"
            aria-checked={ativo}
            aria-label={typeof o.label === "string" && o.label ? undefined : o.title}
            tabIndex={ativo || (!temAtivo && idx === 0) ? 0 : -1}
            title={o.title}
            onClick={() => onChange(o.value)}
            className={cn(
              "relative flex items-center gap-1.5 rounded-sm font-medium transition-colors",
              size === "sm" ? "px-2 py-0.5 text-xs" : "px-2.5 py-1 text-sm",
              ativo ? "text-fg" : "text-muted hover:text-fg-2",
            )}
          >
            {ativo && <motion.span layoutId={`seg-${gid}`} className="absolute inset-0 rounded-sm border border-line bg-surface-4 shadow-e1" transition={slide} />}
            <span className="relative flex items-center gap-1.5">
              {Icon && <Icon size={13} className="shrink-0" />}
              {o.label}
            </span>
          </button>
        );
      })}
    </div>
  );
}

/* ---------------------------------------------------------------------------------------------
   Campos
   --------------------------------------------------------------------------------------------- */

/** Campo de busca com ícone e botão de limpar. `gborder` acende a borda em gradiente no foco. */
export function SearchInput({
  value,
  onChange,
  placeholder = "Buscar…",
  className,
  onEscape,
  onKeyDown,
}: {
  value: string;
  onChange: (v: string) => void;
  placeholder?: string;
  className?: string;
  onEscape?: () => void;
  /** Teclas além do Esc (ex.: ↓ para descer da busca para a lista). */
  onKeyDown?: (e: KeyboardEvent<HTMLInputElement>) => void;
}) {
  return (
    <div className={cn("gborder relative flex h-8 items-center rounded-md border border-line bg-surface-2", className)}>
      <Search size={14} className="pointer-events-none absolute left-2.5 text-muted" />
      <input
        value={value}
        onChange={(e) => onChange(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Escape") {
            e.stopPropagation();
            onChange("");
            onEscape?.();
            return;
          }
          onKeyDown?.(e);
        }}
        placeholder={placeholder}
        aria-label={placeholder}
        className="h-full w-full bg-transparent pr-7 pl-8 text-sm text-fg outline-none placeholder:text-muted"
      />
      {value && (
        <button type="button" aria-label="Limpar busca" onClick={() => onChange("")} className="absolute right-1.5 rounded-xs p-0.5 text-muted hover:text-fg">
          <X size={13} />
        </button>
      )}
    </div>
  );
}

const FIELD = "rounded-md border border-line bg-surface-2 px-2.5 text-base text-fg outline-none transition-colors placeholder:text-muted focus:border-accent-text disabled:opacity-50 aria-invalid:border-danger-text";

export function TextInput({ className, ...rest }: InputHTMLAttributes<HTMLInputElement>) {
  return <input {...rest} className={cn("h-9 w-full", FIELD, className)} />;
}

export function TextArea({ className, ...rest }: TextareaHTMLAttributes<HTMLTextAreaElement>) {
  return <textarea {...rest} className={cn("w-full resize-y py-2 font-mono text-sm", FIELD, className)} />;
}

export function Select<T extends string>({
  value,
  onChange,
  options,
  className,
  ariaLabel,
}: {
  value: T;
  onChange: (v: T) => void;
  options: { value: T; label: string }[];
  className?: string;
  ariaLabel?: string;
}) {
  return (
    <select
      aria-label={ariaLabel}
      value={value}
      onChange={(e) => onChange(e.target.value as T)}
      className={cn("h-9 cursor-pointer appearance-none pr-6 pl-2.5", FIELD, className)}
      style={{
        // Seta própria: a nativa do WebView2 ignora o tema e sai cinza-claro no escuro.
        backgroundImage:
          "linear-gradient(45deg, transparent 50%, currentColor 50%), linear-gradient(135deg, currentColor 50%, transparent 50%)",
        backgroundPosition: "right 12px center, right 7px center",
        backgroundSize: "5px 5px, 5px 5px",
        backgroundRepeat: "no-repeat",
      }}
    >
      {options.map((o) => (
        <option key={o.value} value={o.value}>
          {o.label}
        </option>
      ))}
    </select>
  );
}

/** Seletor de cor da conta. O nativo é feio, mas é o único que abre a paleta do Windows. */
export function ColorInput({ value, onChange, className }: { value: string; onChange: (v: string) => void; className?: string }) {
  return (
    <input
      type="color"
      value={value}
      onChange={(e) => onChange(e.target.value)}
      aria-label="Cor da conta"
      className={cn("h-9 w-12 cursor-pointer rounded-md border border-line bg-surface-2 p-1", className)}
    />
  );
}

/**
 * Rótulo de formulário: texto pequeno em cima, campo embaixo.
 *
 * `error` mostra a mensagem EMBAIXO DO CAMPO, em vermelho, no lugar da dica — é onde o olho
 * está quando o erro acontece (um toast no canto some e cobre o resto da tela). Quem usa marca o
 * campo com `aria-invalid` para a borda acender (ver `FIELD`).
 */
export function Field({
  label,
  hint,
  error,
  children,
  className,
}: {
  label: ReactNode;
  hint?: ReactNode;
  error?: ReactNode;
  children: ReactNode;
  className?: string;
}) {
  return (
    <label className={cn("flex min-w-0 flex-col gap-1", className)}>
      <span className={cn("text-xs", error ? "text-danger-text" : "text-muted")}>{label}</span>
      {children}
      {error ? (
        <span role="alert" className="text-xs text-danger-text">
          {error}
        </span>
      ) : (
        hint && <span className="text-2xs text-muted">{hint}</span>
      )}
    </label>
  );
}
