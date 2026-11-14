/**
 * Menu de contexto / menu suspenso, em portal (vidro nível 3).
 *
 * Por que um componente: o menu "…" do projeto era um `<div>` que só fechava quando o MOUSE saía
 * de cima dele — Esc não fazia nada, clique fora não fazia nada, e pelo teclado não dava para
 * entrar. Aqui fica resolvido uma vez:
 * - abre focando o primeiro item; ↑/↓ andam (dando a volta), Home/End vão às pontas;
 * - Enter/Espaço escolhem; Esc e Tab fecham; clique fora fecha;
 * - ao fechar, o foco VOLTA para quem abriu (`returnFocus`, ou o elemento focado antes);
 * - posição: junto de um retângulo (`anchor`, abre embaixo) ou de um ponto (`at`, clique
 *   direito), sempre dentro da janela.
 *
 *     <Menu open={aberto} onClose={() => setAberto(false)} anchor={btn.current} items={[...]} />
 */

import { AnimatePresence, motion } from "motion/react";
import type { LucideIcon } from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState, type KeyboardEvent, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { cn } from "../lib/cn";
import { quick } from "../lib/motion";

export type MenuEntry =
  | {
      label: ReactNode;
      icon?: LucideIcon;
      onSelect: () => void;
      /** Atalho mostrado à direita (só leitura; quem trata a tecla é a tela). */
      hint?: string;
      danger?: boolean;
      disabled?: boolean;
    }
  | "sep";

export function Menu({
  open,
  onClose,
  items,
  anchor,
  at,
  label,
  width = 240,
  align = "end",
}: {
  open: boolean;
  onClose: () => void;
  items: MenuEntry[];
  /** Elemento junto do qual o menu abre (embaixo, alinhado à direita dele). */
  anchor?: HTMLElement | null;
  /** Ponto da tela (clique direito). Tem prioridade sobre `anchor`. */
  at?: { x: number; y: number } | null;
  /** Com `anchor`: `end` alinha pela borda direita dele (botões no canto direito, o padrão);
   *  `start`, pela esquerda (botões no começo de uma linha, para o menu não invadir o vizinho). */
  align?: "start" | "end";
  label?: string;
  width?: number;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const [pos, setPos] = useState<{ x: number; y: number } | null>(null);
  const antes = useRef<HTMLElement | null>(null);
  const fechar = useRef(onClose);
  fechar.current = onClose;

  useLayoutEffect(() => {
    if (!open) {
      setPos(null);
      return;
    }
    antes.current = (anchor as HTMLElement | null) ?? (document.activeElement as HTMLElement | null);
    const h = ref.current?.offsetHeight ?? items.length * 32;
    let x: number;
    let y: number;
    if (at) {
      x = at.x;
      y = at.y;
    } else if (anchor) {
      const r = anchor.getBoundingClientRect();
      x = align === "start" ? r.left : r.right - width;
      y = r.bottom + 4;
      if (y + h > window.innerHeight - 8) y = r.top - h - 4;
    } else {
      x = window.innerWidth / 2 - width / 2;
      y = window.innerHeight / 3;
    }
    setPos({ x: Math.max(8, Math.min(window.innerWidth - width - 8, x)), y: Math.max(8, Math.min(window.innerHeight - h - 8, y)) });
    // eslint-disable-next-line react-hooks/exhaustive-deps
    // `items.length`: a lista pode crescer com o menu aberto (modelos chegando do CLI). Sem
    // recalcular, um menu aberto para CIMA crescia para baixo e saía da janela.
  }, [open, anchor, at?.x, at?.y, items.length]);

  // Foco no primeiro item ao abrir; Esc/Tab/clique fora fecham; o foco volta para quem abriu.
  useEffect(() => {
    if (!open) return;
    const t = setTimeout(() => itens()[0]?.focus(), 0);
    const onDown = (e: PointerEvent) => {
      if (!ref.current?.contains(e.target as Node)) fechar.current();
    };
    window.addEventListener("pointerdown", onDown, true);
    return () => {
      clearTimeout(t);
      window.removeEventListener("pointerdown", onDown, true);
      // Só devolve o foco se ele estava dentro do menu (clique fora em outro campo não é roubado).
      if (!document.activeElement || document.activeElement === document.body || ref.current?.contains(document.activeElement)) {
        antes.current?.focus?.();
      }
    };
  }, [open]);

  const itens = () => [...(ref.current?.querySelectorAll<HTMLElement>("[role=menuitem]:not([aria-disabled=true])") ?? [])];

  const onKey = (e: KeyboardEvent) => {
    const lista = itens();
    const i = lista.indexOf(document.activeElement as HTMLElement);
    const ir = (n: number) => lista[(n + lista.length) % lista.length]?.focus();
    if (e.key === "ArrowDown") ir(i + 1);
    else if (e.key === "ArrowUp") ir(i - 1);
    else if (e.key === "Home") ir(0);
    else if (e.key === "End") ir(lista.length - 1);
    else if (e.key === "Escape" || e.key === "Tab") onClose();
    else return;
    e.preventDefault();
    e.stopPropagation();
  };

  return createPortal(
    <AnimatePresence>
      {open && (
        <motion.div
          ref={ref}
          role="menu"
          aria-label={label}
          initial={{ opacity: 0, y: -4, scale: 0.98 }}
          animate={{ opacity: pos ? 1 : 0, y: 0, scale: 1 }}
          exit={{ opacity: 0, y: -4, scale: 0.98 }}
          transition={quick}
          onKeyDown={onKey}
          // Altura máxima com rolagem: uma lista longa (14 modelos) passava da altura da janela.
          className="glass-3 fixed z-[75] flex max-h-[min(70vh,520px)] flex-col gap-0.5 overflow-y-auto rounded-md p-1"
          style={{ left: pos?.x ?? -9999, top: pos?.y ?? -9999, width }}
        >
          {items.map((it, i) =>
            it === "sep" ? (
              <div key={i} role="separator" className="my-0.5 h-px bg-line" />
            ) : (
              <button
                key={i}
                type="button"
                role="menuitem"
                tabIndex={-1}
                aria-disabled={it.disabled || undefined}
                onClick={() => {
                  if (it.disabled) return;
                  onClose();
                  it.onSelect();
                }}
                className={cn(
                  "flex w-full items-center gap-2 rounded-sm px-2 py-1.5 text-left text-sm transition-colors",
                  // Anel para dentro: com o deslocamento padrão (+2px) ele seria cortado pela borda do menu.
                  "hover:bg-row-hover focus-visible:bg-row-active focus-visible:outline-offset-[-2px]",
                  it.danger ? "text-danger-text" : "text-fg-2 hover:text-fg focus-visible:text-fg",
                  it.disabled && "cursor-not-allowed opacity-50",
                )}
              >
                {it.icon && <it.icon size={14} className="shrink-0" />}
                <span className="min-w-0 flex-1">{it.label}</span>
                {it.hint && <kbd className="shrink-0 text-2xs text-muted">{it.hint}</kbd>}
              </button>
            ),
          )}
        </motion.div>
      )}
    </AnimatePresence>,
    document.body,
  );
}
