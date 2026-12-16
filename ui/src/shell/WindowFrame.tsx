/**
 * Moldura própria da janela: botões de janela e as 8 alças de redimensionar.
 *
 * Com `decorations: false` o Windows não desenha nada, então:
 * - **arrastar**: `data-tauri-drag-region` na barra de título (o Tauri também trata o duplo
 *   clique como maximizar), e `windowApi.startDragging()` à mão onde o elemento precisa
 *   responder ao clique;
 * - **redimensionar**: 8 alças invisíveis fixas nas bordas e nos cantos, cada uma chamando
 *   `startResizeDragging(direção)`. O `tao` (por baixo do Tauri) mantém `WS_THICKFRAME` na
 *   janela sem moldura, então o encaixe nas laterais e o `Win+seta` continuam funcionando — as
 *   alças são o que falta para arrastar a borda com o mouse;
 * - **maximizada**: as alças somem (não há o que redimensionar) e os cantos arredondados são
 *   zerados pelo `[data-maximized="true"]` no CSS.
 */

import { Maximize2, Minimize2, Minus, X } from "lucide-react";
import { windowApi, type ResizeDir } from "../lib/tauri";
import { useTheme } from "../stores/theme";
import { cn } from "../lib/cn";

/* ---------------------------------------------------------------------------------------------
   Botões de janela
   --------------------------------------------------------------------------------------------- */

/**
 * Minimizar / maximizar / fechar.
 *
 * Medidas: 46x32 cada, como os botões nativos do Windows 11 — é a área de clique que o usuário
 * já conhece, e o canto superior direito tem de continuar funcionando como alvo grande. O de
 * fechar fica vermelho no hover, também como o do sistema.
 */
export function WindowControls() {
  const maximized = useTheme((s) => s.maximized);
  const botao = "flex h-8 w-[46px] shrink-0 items-center justify-center text-fg-2 transition-colors";
  return (
    <div className="flex shrink-0 items-stretch">
      <button type="button" aria-label="Minimizar" title="Minimizar" onClick={() => void windowApi.minimize()} className={cn(botao, "hover:bg-row-hover hover:text-fg")}>
        <Minus size={15} />
      </button>
      <button
        type="button"
        aria-label={maximized ? "Restaurar" : "Maximizar"}
        title={maximized ? "Restaurar" : "Maximizar"}
        onClick={() => void windowApi.toggleMaximize()}
        className={cn(botao, "hover:bg-row-hover hover:text-fg")}
      >
        {/* O ícone mostra o que o clique FAZ: setas para fora maximizam, para dentro restauram. */}
        {maximized ? <Minimize2 size={13} /> : <Maximize2 size={13} />}
      </button>
      <button
        type="button"
        aria-label="Fechar"
        title="Fechar"
        onClick={() => void windowApi.close()}
        className={cn(botao, "hover:bg-danger hover:text-on-semantic")}
      >
        <X size={16} />
      </button>
    </div>
  );
}

/* ---------------------------------------------------------------------------------------------
   Alças de redimensionar
   --------------------------------------------------------------------------------------------- */

/** Uma alça por borda e por canto. O canto é maior, senão é impossível acertar. */
const HANDLES: { dir: ResizeDir; style: React.CSSProperties; cursor: string }[] = [
  { dir: "North", style: { top: 0, left: 10, right: 10, height: "var(--w-resize)" }, cursor: "ns-resize" },
  { dir: "South", style: { bottom: 0, left: 10, right: 10, height: "var(--w-resize)" }, cursor: "ns-resize" },
  { dir: "West", style: { left: 0, top: 10, bottom: 10, width: "var(--w-resize)" }, cursor: "ew-resize" },
  { dir: "East", style: { right: 0, top: 10, bottom: 10, width: "var(--w-resize)" }, cursor: "ew-resize" },
  { dir: "NorthWest", style: { top: 0, left: 0, width: 12, height: 12 }, cursor: "nwse-resize" },
  { dir: "NorthEast", style: { top: 0, right: 0, width: 12, height: 12 }, cursor: "nesw-resize" },
  { dir: "SouthWest", style: { bottom: 0, left: 0, width: 12, height: 12 }, cursor: "nesw-resize" },
  { dir: "SouthEast", style: { bottom: 0, right: 0, width: 12, height: 12 }, cursor: "nwse-resize" },
];

export function ResizeHandles() {
  return (
    <>
      {HANDLES.map((h) => (
        <div
          key={h.dir}
          className="resize-handle"
          style={{ ...h.style, cursor: h.cursor }}
          // `pointerdown` e não `mousedown`: o `startResizeDragging` assume o controle do
          // ponteiro, e com `mousedown` o WebView2 às vezes perde a captura no meio.
          onPointerDown={(e) => {
            if (e.button !== 0) return;
            e.preventDefault();
            void windowApi.startResizeDragging(h.dir);
          }}
        />
      ))}
    </>
  );
}
