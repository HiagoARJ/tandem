/**
 * Dica de ferramenta própria, em portal.
 *
 * Por que não o `title=""` nativo: o do Windows aparece depois de ~1s, ignora o tema, não
 * respeita `\n` de forma consistente e é cortado em telas com escala. O nosso abre em 250 ms,
 * é vidro nível 3 e aceita várias linhas.
 *
 * Fica num portal no `body` de propósito: dentro de um contêiner rolável (a árvore da barra
 * lateral), uma dica posicionada em relação ao pai seria cortada pelo `overflow`.
 */

import { AnimatePresence, motion } from "motion/react";
import { useCallback, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { quick } from "../lib/motion";

export function Tooltip({
  content,
  children,
  side = "top",
  delay = 250,
  className,
  maxWidth = 320,
}: {
  content: ReactNode;
  children: ReactNode;
  side?: "top" | "bottom" | "right" | "left";
  delay?: number;
  className?: string;
  maxWidth?: number;
}) {
  const ancora = useRef<HTMLSpanElement>(null);
  const dica = useRef<HTMLDivElement>(null);
  const [open, setOpen] = useState(false);
  const [pos, setPos] = useState<{ x: number; y: number } | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);

  const abrir = useCallback(() => {
    clearTimeout(timer.current);
    timer.current = setTimeout(() => setOpen(true), delay);
  }, [delay]);

  const fechar = useCallback(() => {
    clearTimeout(timer.current);
    setOpen(false);
  }, []);

  useLayoutEffect(() => {
    if (!open || !ancora.current) return;
    const r = ancora.current.getBoundingClientRect();
    const w = dica.current?.offsetWidth ?? 200;
    const h = dica.current?.offsetHeight ?? 30;
    let x: number;
    let y: number;
    if (side === "right" || side === "left") {
      x = side === "right" ? r.right + 8 : r.left - w - 8;
      y = r.top + r.height / 2 - h / 2;
    } else {
      x = r.left + r.width / 2 - w / 2;
      y = side === "top" ? r.top - h - 8 : r.bottom + 8;
      // Não cabe em cima: vira para baixo em vez de sair da tela.
      if (y < 4) y = r.bottom + 8;
    }
    setPos({
      x: Math.max(8, Math.min(window.innerWidth - w - 8, x)),
      y: Math.max(4, Math.min(window.innerHeight - h - 4, y)),
    });
  }, [open, side, content]);

  if (content == null || content === "" || content === false) return <>{children}</>;

  return (
    <>
      <span ref={ancora} className={className ?? "inline-flex min-w-0"} onPointerEnter={abrir} onPointerLeave={fechar} onFocus={abrir} onBlur={fechar}>
        {children}
      </span>
      {createPortal(
        <AnimatePresence>
          {open && (
            <motion.div
              ref={dica}
              role="tooltip"
              initial={{ opacity: 0, y: side === "top" ? 4 : -4 }}
              // Só aparece depois de medir: sem isso ela pisca no canto superior esquerdo.
              animate={{ opacity: pos ? 1 : 0, y: 0 }}
              exit={{ opacity: 0 }}
              transition={quick}
              className="glass-3 pointer-events-none fixed z-[70] rounded-sm px-2 py-1.5 text-xs whitespace-pre-line text-fg"
              style={{ left: pos?.x ?? -9999, top: pos?.y ?? -9999, maxWidth }}
            >
              {content}
            </motion.div>
          )}
        </AnimatePresence>,
        document.body,
      )}
    </>
  );
}
