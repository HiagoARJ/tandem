/**
 * Mostra um terminal no painel de baixo. A instância do xterm.js é da loja (`store.ts`) e
 * sobrevive a este componente: aqui o elemento dela só é pendurado na tela e ajustado ao
 * tamanho do painel a cada mudança (arrastar a borda, abrir o painel de git, maximizar).
 */

import "@xterm/xterm/css/xterm.css";
import { useLayoutEffect, useRef } from "react";
import { encaixar, instanciaDe } from "./store";

export function TerminalPane({ id }: { id: number }) {
  const caixa = useRef<HTMLDivElement>(null);

  useLayoutEffect(() => {
    const inst = instanciaDe(id);
    const el = caixa.current;
    if (!inst || !el) return;
    el.appendChild(inst.host);
    encaixar(id);
    inst.term.focus();
    const ro = new ResizeObserver(() => encaixar(id));
    ro.observe(el);
    return () => {
      ro.disconnect();
      inst.host.remove();
    };
  }, [id]);

  // `data-terminal`: os atalhos globais do app (`App.tsx`) não valem com o foco aqui dentro.
  return <div ref={caixa} data-terminal className="min-h-0 flex-1 overflow-hidden py-1 pl-3" />;
}
