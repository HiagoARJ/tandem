/**
 * Superfícies de vidro: cartão, cabeçalho de cartão, esqueleto, estado vazio e estado de erro.
 *
 * **Regra de performance que vale para tudo aqui:** `backdrop-filter` (ou seja, a classe
 * `glass-N`) só em CONTÊINER. Um cartão por item de uma lista rolável de 300 projetos cria 300
 * camadas de composição e a rolagem trava. Dentro de uma lista, use a linha simples (`bg-row-hover`
 * no hover) e deixe o vidro no painel que a envolve.
 */

import { motion, type HTMLMotionProps } from "motion/react";
import { CircleAlert, type LucideIcon } from "lucide-react";
import type { CSSProperties, ReactNode } from "react";
import { cn } from "../lib/cn";
import { staggerCards, viewVariants } from "../lib/motion";

export type GlassLevel = 1 | 2 | 3 | 4;

/**
 * Cartão de vidro.
 *
 * - `level`: 2 é o padrão (painel dentro da casca); 3 para cartão em destaque e popover; 4 para
 *   o que flutua sobre tudo.
 * - `interactive`: levanta 2px no hover e acende a borda. Use só no que é clicável.
 * - `lustre`: reflexo que segue o cursor. Ligado por padrão quando `interactive`.
 * - `accent`: a cor da conta (`AccountView.color`). Vira `--acc` para o cartão e tudo dentro,
 *   e pinta a faixa de cima.
 */
export function GlassCard({
  level = 2,
  interactive,
  lustre,
  accent,
  className,
  style,
  children,
  ...rest
}: HTMLMotionProps<"div"> & { level?: GlassLevel; interactive?: boolean; lustre?: boolean; accent?: string }) {
  const brilho = lustre ?? !!interactive;
  return (
    <motion.div
      className={cn(
        // `ui-card`: gancho estável e sem estilo próprio; os temas da coleção estilizam o cartão
        // por ele (borda grossa no Neo-Brutal, volume no Argila, relevo no Relevo...).
        `ui-card glass-${level} rounded-lg`,
        brilho && "lustre",
        interactive && "rise cursor-pointer",
        accent && "border-t-2 border-t-acc",
        className,
      )}
      style={{ ...(accent ? ({ "--acc": accent } as CSSProperties) : null), ...style }}
      {...rest}
    >
      {children}
    </motion.div>
  );
}

/** Cabeçalho de cartão: ícone em bloco, título, subtítulo e ações à direita. */
export function CardHeader({
  title,
  subtitle,
  icon: Icon,
  actions,
  className,
}: {
  title: ReactNode;
  subtitle?: ReactNode;
  icon?: LucideIcon;
  actions?: ReactNode;
  className?: string;
}) {
  return (
    <div className={cn("flex items-start gap-3 px-4 pt-3.5 pb-2.5", className)}>
      {Icon && (
        <div className="mt-0.5 flex h-8 w-8 shrink-0 items-center justify-center rounded-sm bg-acc-soft text-acc-text">
          <Icon size={17} />
        </div>
      )}
      <div className="min-w-0 flex-1">
        <h3 className="text-lg font-semibold text-fg">{title}</h3>
        {subtitle && <div className="mt-0.5 text-xs text-muted">{subtitle}</div>}
      </div>
      {actions && <div className="flex shrink-0 items-center gap-1.5">{actions}</div>}
    </div>
  );
}

/**
 * Raiz de uma PÁGINA de conteúdo (Contas, Consumo, chat). Resolve duas coisas que todo mundo
 * erra sozinho:
 *
 * 1. **Rolagem.** O painel da aba é `absolute inset-0 overflow-hidden`, então a página precisa
 *    ser o contêiner de rolagem (`h-full overflow-y-auto`). Sem isso o conteúdo que passa da
 *    altura da janela simplesmente some no rodapé.
 * 2. **Contraste.** Aplica a camada `.layer` sobre o Mica. Texto corrido direto sobre o Mica
 *    depende do papel de parede do usuário e pode cair para 1,1:1.
 *
 * **Contrato para a leva 2:** a visão de chat e o painel de consumo devem usar `<Page>` como
 * raiz (ou, se precisarem de um layout próprio de duas áreas, aplicar `layer` + o contêiner de
 * rolagem à mão, com `min-h-0` em todo flex do caminho).
 */
export function Page({
  children,
  maxWidth = 1100,
  className,
  bodyClassName,
}: {
  children: ReactNode;
  /** Largura máxima do miolo. `0` = ocupa tudo (chat e painel largo). */
  maxWidth?: number;
  className?: string;
  bodyClassName?: string;
}) {
  return (
    <div className={cn("layer h-full overflow-x-hidden overflow-y-auto", className)}>
      <div
        className={cn("mx-auto flex w-full flex-col gap-5 px-7 py-6 pb-14", bodyClassName)}
        style={maxWidth ? { maxWidth } : undefined}
      >
        {children}
      </div>
    </div>
  );
}

/** Seção de página: título, descrição e conteúdo. Sem vidro — é só agrupamento. */
export function Section({
  title,
  description,
  actions,
  children,
  className,
}: {
  title?: ReactNode;
  description?: ReactNode;
  actions?: ReactNode;
  children?: ReactNode;
  className?: string;
}) {
  return (
    <section className={cn("flex flex-col gap-2.5", className)}>
      {(title || actions) && (
        <div className="flex items-start justify-between gap-4">
          <div className="min-w-0">
            {title && <h3 className="text-lg font-semibold text-fg">{title}</h3>}
            {description && <p className="mt-0.5 text-sm text-muted">{description}</p>}
          </div>
          {actions && <div className="flex shrink-0 items-center gap-2">{actions}</div>}
        </div>
      )}
      {children}
    </section>
  );
}

/** Retângulo de esqueleto com brilho passando. */
export function Skeleton({ className, style }: { className?: string; style?: CSSProperties }) {
  return <div className={cn("skeleton", className)} style={style} aria-hidden />;
}

/** Esqueleto de lista (barra lateral, histórico) enquanto a primeira carga não volta. */
export function SkeletonRows({ rows = 6, className }: { rows?: number; className?: string }) {
  return (
    <div className={cn("flex flex-col gap-2", className)} aria-busy="true" aria-label="Carregando">
      {Array.from({ length: rows }, (_, i) => (
        <div key={i} className="flex items-center gap-2.5">
          <Skeleton className="h-4 w-4 rounded-xs" />
          <div className="flex-1">
            {/* Larguras variadas de propósito: esqueleto com tudo do mesmo tamanho parece tabela. */}
            <Skeleton className="h-2.5" style={{ width: `${52 + ((i * 37) % 38)}%` }} />
          </div>
          <Skeleton className="h-2.5 w-8" />
        </div>
      ))}
    </div>
  );
}

/**
 * Estado vazio desenhado: ícone, título, explicação e (opcional) a ação que resolve.
 *
 * O bloco de texto vai dentro de um `.veil`: um estado vazio costuma aparecer na área central,
 * que é Mica puro, e texto sobre o Mica não tem contraste garantido (depende do papel de parede
 * do usuário). `plain` desliga o véu para quando já se está sobre vidro.
 */
export function EmptyState({
  icon: Icon,
  title,
  description,
  action,
  plain,
  className,
}: {
  icon: LucideIcon;
  title: ReactNode;
  description?: ReactNode;
  action?: ReactNode;
  plain?: boolean;
  className?: string;
}) {
  return (
    <motion.div
      variants={viewVariants}
      initial="initial"
      animate="animate"
      className={cn("flex flex-col items-center justify-center text-center", className)}
    >
      <div className={cn("flex max-w-md flex-col items-center px-6 py-10", !plain && "veil")}>
        <div className="mb-3.5 flex h-13 w-13 items-center justify-center rounded-xl bg-surface-3 text-fg-2">
          <Icon size={24} />
        </div>
        <h3 className="text-lg font-semibold text-fg">{title}</h3>
        {description && <p className="mt-1 text-sm text-muted">{description}</p>}
        {action && <div className="mt-4">{action}</div>}
      </div>
    </motion.div>
  );
}

/** Caixa de erro em linha (não é um toast: fica onde o erro aconteceu). */
export function ErrorBox({ children, className }: { children: ReactNode; className?: string }) {
  return (
    <div
      role="alert"
      className={cn("flex items-start gap-2 rounded-md border border-danger-text/35 bg-danger-soft px-3 py-2 text-sm text-danger-text", className)}
    >
      <CircleAlert size={15} className="mt-0.5 shrink-0" />
      <div className="min-w-0">{children}</div>
    </div>
  );
}

/** Aviso em linha, por tom. Para explicação e consequência, não para erro de comando. */
export function Notice({
  tone = "info",
  children,
  className,
}: {
  tone?: "info" | "warn" | "ok";
  children: ReactNode;
  className?: string;
}) {
  const tones = {
    info: "border-info-text/30 bg-info-soft text-info-text",
    warn: "border-warn-text/30 bg-warn-soft text-warn-text",
    ok: "border-ok-text/30 bg-ok-soft text-ok-text",
  };
  return <div className={cn("rounded-md border px-3 py-2 text-sm", tones[tone], className)}>{children}</div>;
}

/** Atraso em cascata para uma grade de cartões. Reexportado aqui por conveniência. */
export { staggerCards };
