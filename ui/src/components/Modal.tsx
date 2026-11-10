/**
 * Diálogo modal (vidro nível 4) e a variante de confirmação.
 *
 * O que está resolvido aqui e não deve ser refeito em cada tela:
 * - foco: guarda quem tinha o foco, foca o primeiro elemento útil (ou o marcado com
 *   `data-autofocus`) e **devolve** o foco ao fechar;
 * - armadilha de Tab: o foco não escapa do diálogo;
 * - `Escape` fecha, a não ser que `locked` (ex.: uma cópia em andamento);
 * - `createPortal` no `body`: o diálogo não é cortado por nenhum contêiner com `overflow`;
 * - `AnimatePresence`: tem animação de SAÍDA, que é a razão de ter trocado para React.
 */

import { AnimatePresence, motion } from "motion/react";
import { X, type LucideIcon } from "lucide-react";
import { useEffect, useId, useRef, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { cn } from "../lib/cn";
import { panelVariants, pop } from "../lib/motion";
import { Button, IconButton, type ButtonVariant } from "./Button";

export type IconTone = "accent" | "warn" | "danger" | "ok";

const TONES: Record<IconTone, string> = {
  accent: "bg-accent-soft text-accent-text",
  warn: "bg-warn-soft text-warn-text",
  danger: "bg-danger-soft text-danger-text",
  ok: "bg-ok-soft text-ok-text",
};

export interface ModalProps {
  open: boolean;
  onClose: () => void;
  title?: ReactNode;
  description?: ReactNode;
  icon?: LucideIcon;
  iconTone?: IconTone;
  children?: ReactNode;
  footer?: ReactNode;
  width?: number;
  /** Trava o fechamento (fundo, X e Escape) enquanto algo está em andamento. */
  locked?: boolean;
}

const FOCUSAVEIS = "button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), a[href], [tabindex]:not([tabindex='-1'])";

export function Modal({ open, onClose, title, description, icon: Icon, iconTone = "accent", children, footer, width = 520, locked }: ModalProps) {
  const ref = useRef<HTMLDivElement>(null);
  const titleId = useId();
  const anterior = useRef<HTMLElement | null>(null);
  // Refs para o efeito não precisar de `onClose`/`locked` nas dependências (senão ele reinstala
  // o ouvinte a cada render e o foco salta).
  const closeRef = useRef(onClose);
  closeRef.current = onClose;
  const lockedRef = useRef(locked);
  lockedRef.current = locked;

  useEffect(() => {
    if (!open) return;
    anterior.current = document.activeElement as HTMLElement | null;
    const t = setTimeout(() => {
      ref.current?.querySelector<HTMLElement>(`[data-autofocus], ${FOCUSAVEIS}`)?.focus();
    }, 30);
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" && !lockedRef.current) {
        e.stopPropagation();
        closeRef.current();
        return;
      }
      if (e.key !== "Tab" || !ref.current) return;
      const f = [...ref.current.querySelectorAll<HTMLElement>(FOCUSAVEIS)];
      if (!f.length) return;
      const [primeiro, ultimo] = [f[0]!, f[f.length - 1]!];
      if (e.shiftKey && document.activeElement === primeiro) {
        e.preventDefault();
        ultimo.focus();
      } else if (!e.shiftKey && document.activeElement === ultimo) {
        e.preventDefault();
        primeiro.focus();
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => {
      clearTimeout(t);
      window.removeEventListener("keydown", onKey, true);
      anterior.current?.focus?.();
    };
  }, [open]);

  return createPortal(
    <AnimatePresence>
      {open && (
        <motion.div className="fixed inset-0 z-50 flex items-center justify-center p-6" initial={{ opacity: 0 }} animate={{ opacity: 1 }} exit={{ opacity: 0 }}>
          {/* Fundo: escurece e desfoca de leve o app atrás. 3px é o suficiente para separar as
              camadas sem transformar a tela inteira numa mancha. */}
          <div className="absolute inset-0 bg-black/45 backdrop-blur-[3px]" onClick={() => !locked && onClose()} />
          <motion.div
            ref={ref}
            role="dialog"
            aria-modal="true"
            aria-labelledby={title ? titleId : undefined}
            className="glass-4 relative flex max-h-[85vh] w-full flex-col overflow-hidden rounded-2xl"
            style={{ maxWidth: width }}
            variants={panelVariants}
            initial="initial"
            animate="animate"
            exit="exit"
            transition={pop}
          >
            {(title || Icon) && (
              <div className="flex items-start gap-3 px-5 pt-4 pb-2">
                {Icon && <div className={cn("mt-0.5 flex h-9 w-9 shrink-0 items-center justify-center rounded-lg", TONES[iconTone])}>{<Icon size={19} />}</div>}
                <div className="min-w-0 flex-1">
                  {title && (
                    <h2 id={titleId} className="text-xl font-semibold text-fg">
                      {title}
                    </h2>
                  )}
                  {description && <div className="mt-1 text-sm text-fg-2">{description}</div>}
                </div>
                {!locked && <IconButton icon={X} label="Fechar" onClick={onClose} size={28} />}
              </div>
            )}
            {children && <div className="min-h-0 flex-1 overflow-auto px-5 pb-3">{children}</div>}
            {footer && <div className="flex items-center justify-end gap-2 border-t border-line px-5 py-3">{footer}</div>}
          </motion.div>
        </motion.div>
      )}
    </AnimatePresence>,
    document.body,
  );
}

export function ConfirmModal({
  open,
  onClose,
  onConfirm,
  title,
  description,
  children,
  confirmLabel = "Confirmar",
  cancelLabel = "Cancelar",
  variant = "primary",
  icon,
  tone,
  loading,
  confirmDisabled,
  width,
}: {
  open: boolean;
  onClose: () => void;
  onConfirm: () => void;
  title: ReactNode;
  description?: ReactNode;
  children?: ReactNode;
  confirmLabel?: string;
  cancelLabel?: string;
  variant?: ButtonVariant;
  icon?: LucideIcon;
  tone?: IconTone;
  loading?: boolean;
  confirmDisabled?: boolean;
  width?: number;
}) {
  return (
    <Modal
      open={open}
      onClose={onClose}
      title={title}
      description={description}
      icon={icon}
      iconTone={tone ?? (variant === "danger" ? "danger" : "accent")}
      locked={loading}
      width={width}
      footer={
        <>
          <Button variant="subtle" onClick={onClose} disabled={loading}>
            {cancelLabel}
          </Button>
          <Button variant={variant} onClick={onConfirm} loading={loading} disabled={confirmDisabled} data-autofocus>
            {confirmLabel}
          </Button>
        </>
      }
    >
      {children}
    </Modal>
  );
}
