/**
 * Visualizador de imagem em tela cheia (o pedido novo do usuário).
 *
 * ===== O QUE FAZ =====
 * - fundo de vidro escurecido sobre o app;
 * - a miniatura **cresce** para o visualizador: a `<img>` pequena e a grande compartilham o
 *   `layoutId` do Framer, que é a transição de elemento compartilhado (um elemento só, que
 *   viaja). Ao fechar, ela encolhe de volta para a miniatura, inclusive se a transcrição rolou
 *   no meio do caminho — o Framer remede a caixa de destino na hora;
 * - zoom pela roda do mouse (em volta do cursor, não do centro) e pelos botões;
 * - arrastar para mover quando ampliada;
 * - duplo clique alterna "ajustar à tela" e "100%" (tamanho real em pixels);
 * - setas do teclado navegam entre as imagens **da mesma mensagem**;
 * - `Esc` fecha; `+`/`-` dão zoom; `0` volta para o ajuste;
 * - copiar para a área de transferência e salvar em arquivo (diálogo nativo, no Rust).
 *
 * ===== COMO SE USA =====
 *     <ImageViewerProvider>  …a visão do chat…  </ImageViewerProvider>
 *     const { open } = useImageViewer();
 *     open(imagensDaMensagem, indiceClicado);
 * ou, mais curto, a miniatura pronta: `<Thumb images={...} index={i} />`.
 *
 * ===== DETALHES QUE PARECEM DETALHE E NÃO SÃO =====
 * - **`useMotionValue` em vez de `useState` para zoom/deslocamento.** Arrastar precisa ser 1:1
 *   com o mouse (`.set()`, sem animação) e a roda precisa de mola (`animate()`); os dois no
 *   mesmo `animate={{...}}` brigariam. Com valores de movimento, nenhum dos dois passa pelo
 *   React: zero re-render por quadro enquanto se arrasta.
 * - **O `layoutId` não leva o zoom.** O zoom fica num invólucro POR FORA da imagem, e é zerado
 *   ao abrir, ao trocar de imagem e ao fechar. Se a imagem com `layoutId` estivesse escalada na
 *   hora da medição, o Framer calcularia a caixa errada e a animação saltaria.
 * - **A miniatura fica `invisible`, não desmontada**, enquanto a imagem dela está no
 *   visualizador: `visibility: hidden` mantém o espaço no layout (a mensagem não "pula") e o
 *   Framer continua conseguindo medir a caixa de origem/destino.
 */

import { AnimatePresence, animate, motion, useMotionValue } from "motion/react";
import { ChevronLeft, ChevronRight, Copy, Maximize2, Save, Scan, X, ZoomIn, ZoomOut } from "lucide-react";
import { createContext, useCallback, useContext, useEffect, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { toast } from "sonner";
import { cn } from "../lib/cn";
import { errMsg } from "../lib/tauri";
import { pop, snappy } from "../lib/motion";
import { IconButton } from "../components/Button";
import { Tooltip } from "../components/Tooltip";
import { chatApi } from "./api";

/* =============================================================================================
   Modelo
   ============================================================================================= */

/** Uma imagem do chat. `data` é a fonte da verdade; a `src` sai dela. */
export interface ChatImage {
  /** Identidade estável — é o `layoutId` do Framer. Único no documento. */
  id: string;
  /** `image/png`, `image/jpeg`, `image/gif` ou `image/webp`. */
  mediaType: string;
  /** Base64 **sem** o prefixo `data:` (é o formato do backend, nos dois sentidos). */
  data: string;
  name: string;
}

/** `src` de uma imagem do chat. */
export function imageSrc(i: ChatImage): string {
  return `data:${i.mediaType};base64,${i.data}`;
}

const LIMITE_ZOOM = { min: 0.15, max: 14 } as const;

/* =============================================================================================
   Contexto
   ============================================================================================= */

interface ViewerCtx {
  /** Abre o visualizador no índice `index` de `images` (as imagens da mesma mensagem). */
  open: (images: ChatImage[], index: number) => void;
  /** Id da imagem que está no visualizador agora — a miniatura dela se esconde. */
  activeId: string | null;
}

const Ctx = createContext<ViewerCtx>({ open: () => undefined, activeId: null });

export function useImageViewer(): ViewerCtx {
  return useContext(Ctx);
}

/**
 * O visualizador está aberto? Consultado pelos atalhos de teclado do chat (permissão, composer),
 * que precisam ficar quietos enquanto ele tem o foco — `1`/`2`/`3` não podem aprovar uma
 * ferramenta enquanto o usuário olha uma imagem.
 */
let abertoAgora = false;
export function isImageViewerOpen(): boolean {
  return abertoAgora;
}

/* =============================================================================================
   Provedor
   ============================================================================================= */

export function ImageViewerProvider({ children }: { children: ReactNode }) {
  const [grupo, setGrupo] = useState<ChatImage[] | null>(null);
  const [indice, setIndice] = useState(0);
  // Fica setado até a animação de SAÍDA terminar: sem isso a miniatura reapareceria no meio do
  // encolhimento e a gente veria a mesma imagem duas vezes.
  const [activeId, setActiveId] = useState<string | null>(null);
  /**
   * Espelhos em ref do grupo e do índice.
   *
   * `navegar` precisa ler os dois e escrever em TRÊS estados. A primeira versão fazia isso
   * aninhando `setIndice` dentro do atualizador de `setGrupo` — e atualizador de estado tem de
   * ser função pura: o StrictMode do React 19 chama cada um duas vezes em desenvolvimento, e a
   * seta do teclado pulava duas imagens de uma vez. Com as refs, `navegar` calcula o destino
   * fora de qualquer atualizador e só então escreve.
   */
  const grupoRef = useRef<ChatImage[] | null>(null);
  const indiceRef = useRef(0);
  grupoRef.current = grupo;

  const open = useCallback((images: ChatImage[], index: number) => {
    if (!images.length) return;
    const i = Math.min(Math.max(index, 0), images.length - 1);
    grupoRef.current = images;
    indiceRef.current = i;
    setGrupo(images);
    setIndice(i);
    setActiveId(images[i]!.id);
    abertoAgora = true;
  }, []);

  const close = useCallback(() => {
    setGrupo(null);
    abertoAgora = false;
  }, []);

  const navegar = useCallback((passo: number) => {
    const g = grupoRef.current;
    if (!g || g.length < 2) return;
    const n = (indiceRef.current + passo + g.length) % g.length;
    indiceRef.current = n;
    setIndice(n);
    setActiveId(g[n]!.id);
  }, []);

  const atual = grupo?.[indice] ?? null;

  return (
    <Ctx.Provider value={{ open, activeId }}>
      {children}
      {createPortal(
        <AnimatePresence onExitComplete={() => setActiveId(null)}>
          {atual && grupo && <Palco image={atual} index={indice} total={grupo.length} onClose={close} onNavigate={navegar} />}
        </AnimatePresence>,
        document.body,
      )}
    </Ctx.Provider>
  );
}

/* =============================================================================================
   Área do visualizador
   ============================================================================================= */

function Palco({
  image,
  index,
  total,
  onClose,
  onNavigate,
}: {
  image: ChatImage;
  index: number;
  total: number;
  onClose: () => void;
  onNavigate: (passo: number) => void;
}) {
  const palco = useRef<HTMLDivElement>(null);
  /** Área útil do palco (sem o respiro). Nunca é transformada, então serve de régua. */
  const area = useRef<HTMLDivElement>(null);
  const img = useRef<HTMLImageElement>(null);
  const escala = useMotionValue(1);
  const dx = useMotionValue(0);
  const dy = useMotionValue(0);
  /** Espelho do zoom em estado React, só para o rótulo "120%" e para habilitar o arraste. */
  const [zoom, setZoom] = useState(1);
  /**
   * Tamanho exibido ÷ tamanho natural, no ajuste. É o que transforma a escala interna
   * (1 = ajustado) na porcentagem real que o usuário espera ler.
   */
  const [razaoAjuste, setRazaoAjuste] = useState(1);
  const [salvando, setSalvando] = useState(false);

  const src = imageSrc(image);
  const umParaUm = razaoAjuste > 0 ? 1 / razaoAjuste : 1;

  // Reflete o valor de movimento no estado (uma vez por quadro, não por evento).
  useEffect(() => escala.on("change", (v) => setZoom(v)), [escala]);

  /** Volta ao ajuste. Chamado ao abrir, ao trocar de imagem e antes de fechar. */
  const ajustar = useCallback(
    (animado = true) => {
      if (animado) {
        void animate(escala, 1, snappy);
        void animate(dx, 0, snappy);
        void animate(dy, 0, snappy);
      } else {
        escala.set(1);
        dx.set(0);
        dy.set(0);
      }
    },
    [escala, dx, dy],
  );

  // Imagem nova (abertura ou navegação): começa sempre ajustada e sem deslocamento.
  useEffect(() => {
    ajustar(false);
  }, [image.id, ajustar]);

  /**
   * Zoom mantendo fixo o ponto sob o cursor.
   *
   * Com `translate(t) scale(z)` em volta do centro do palco, um ponto do conteúdo `c` aparece em
   * `s = t + z·c`. Para `s` não se mover ao trocar `z` por `z'`:
   *     t' = s·(1 − z'/z) + t·(z'/z)
   * `ponto` é a posição do cursor em relação ao CENTRO do palco (em pixels de tela).
   */
  const zoomPara = useCallback(
    (alvo: number, ponto?: { x: number; y: number }, animado = true) => {
      const z = escala.get();
      const z2 = Math.min(LIMITE_ZOOM.max, Math.max(LIMITE_ZOOM.min, alvo));
      if (z2 === z) return;
      const k = z2 / z;
      const s = ponto ?? { x: 0, y: 0 };
      const tx = s.x * (1 - k) + dx.get() * k;
      const ty = s.y * (1 - k) + dy.get() * k;
      if (animado) {
        void animate(escala, z2, snappy);
        void animate(dx, tx, snappy);
        void animate(dy, ty, snappy);
      } else {
        escala.set(z2);
        dx.set(tx);
        dy.set(ty);
      }
    },
    [escala, dx, dy],
  );

  /**
   * Zoom pela roda do mouse.
   *
   * Ouvinte NATIVO com `{ passive: false }`, e não `onWheel` do React: o React registra `wheel`
   * no contêiner raiz como **passivo**, e num ouvinte passivo o `preventDefault()` é ignorado
   * (com aviso no console). Sem o `preventDefault`, cada giro da roda sobre o visualizador
   * rolava a transcrição que está atrás dele.
   */
  useEffect(() => {
    const el = palco.current;
    if (!el) return;
    const h = (e: WheelEvent) => {
      e.preventDefault();
      const r = el.getBoundingClientRect();
      const ponto = { x: e.clientX - (r.left + r.width / 2), y: e.clientY - (r.top + r.height / 2) };
      // Exponencial: cada passo da roda MULTIPLICA, então o zoom parece igualmente suave em
      // 20% e em 800%. `deltaMode` 1 = linhas (roda), 0 = pixels (touchpad).
      const passos = e.deltaMode === 1 ? e.deltaY * 16 : e.deltaY;
      zoomPara(escala.get() * Math.exp(-passos * 0.0016), ponto, false);
    };
    el.addEventListener("wheel", h, { passive: false });
    return () => el.removeEventListener("wheel", h);
  }, [zoomPara, escala]);

  /**
   * O ponteiro ARRASTOU (passou de alguns pixels) desde que foi pressionado?
   *
   * Serve para o clique que encerra um arraste não fechar o visualizador: arrastar a imagem
   * ampliada por cima da área vazia do palco terminava com um `click` cujo alvo é o próprio
   * palco — exatamente a condição de "clicou no vazio, feche" — e o visualizador fechava no
   * fim de todo arraste.
   */
  const arrastou = useRef(false);

  /** Arrastar para mover. Só faz sentido ampliada; no ajuste a imagem cabe inteira. */
  const onPointerDown = (e: React.PointerEvent) => {
    if (escala.get() <= 1.001 || e.button !== 0) return;
    e.preventDefault();
    arrastou.current = false;
    const alvo = e.currentTarget as HTMLElement;
    alvo.setPointerCapture(e.pointerId);
    const inicio = { x: e.clientX, y: e.clientY, tx: dx.get(), ty: dy.get() };
    const mover = (ev: PointerEvent) => {
      if (Math.abs(ev.clientX - inicio.x) + Math.abs(ev.clientY - inicio.y) > 4) arrastou.current = true;
      dx.set(inicio.tx + (ev.clientX - inicio.x));
      dy.set(inicio.ty + (ev.clientY - inicio.y));
    };
    const soltar = () => {
      alvo.removeEventListener("pointermove", mover);
      alvo.removeEventListener("pointerup", soltar);
      alvo.removeEventListener("pointercancel", soltar);
    };
    alvo.addEventListener("pointermove", mover);
    alvo.addEventListener("pointerup", soltar);
    alvo.addEventListener("pointercancel", soltar);
  };

  /** Duplo clique: ajustar ↔ 100%. Numa imagem que já cabe inteira, vai para 2× (senão o gesto
   *  não faria nada e pareceria quebrado). */
  const onDoubleClick = (e: React.MouseEvent) => {
    const r = palco.current?.getBoundingClientRect();
    const ponto = r ? { x: e.clientX - (r.left + r.width / 2), y: e.clientY - (r.top + r.height / 2) } : undefined;
    const ampliado = escala.get() > 1.001;
    if (ampliado) ajustar();
    else zoomPara(umParaUm > 1.01 ? umParaUm : 2, ponto);
  };

  /** Fecha com a imagem no ajuste, para o `layoutId` encolher sem distorção. */
  const fechar = useCallback(() => {
    ajustar(false);
    onClose();
  }, [ajustar, onClose]);

  // Teclado. Em captura e com `stopPropagation`: enquanto o visualizador está aberto, o `Esc`
  // não pode interromper o turno do chat nem os números aprovarem uma permissão.
  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      const tecla = e.key;
      const tratadas = ["Escape", "ArrowLeft", "ArrowRight", "+", "=", "-", "_", "0"];
      if (!tratadas.includes(tecla)) return;
      e.preventDefault();
      e.stopPropagation();
      if (tecla === "Escape") fechar();
      else if (tecla === "ArrowLeft") onNavigate(-1);
      else if (tecla === "ArrowRight") onNavigate(1);
      else if (tecla === "+" || tecla === "=") zoomPara(escala.get() * 1.4);
      else if (tecla === "-" || tecla === "_") zoomPara(escala.get() / 1.4);
      else if (tecla === "0") ajustar();
    };
    window.addEventListener("keydown", h, true);
    return () => window.removeEventListener("keydown", h, true);
  }, [fechar, onNavigate, zoomPara, ajustar, escala]);

  /**
   * Mede a razão "tamanho ajustado ÷ tamanho natural".
   *
   * **Calculada, não medida da `<img>`.** A primeira tentativa lia
   * `img.getBoundingClientRect()` no `onLoad`, e dava errado: nesse instante a animação de
   * `layoutId` ainda está no ar, então a caixa medida é a da MINIATURA — o rótulo marcava "20%"
   * numa imagem exibida em 100%. Aqui a razão sai da regra do `object-contain`
   * (`min(1, largura/natural, altura/natural)`) sobre a área útil do palco, que nunca é
   * transformada. Resultado correto no primeiro quadro, animação em curso ou não.
   */
  const medir = useCallback(() => {
    const el = img.current;
    const a = area.current;
    if (!el?.naturalWidth || !a) return;
    const r = a.getBoundingClientRect();
    if (!r.width || !r.height) return;
    setRazaoAjuste(Math.min(1, r.width / el.naturalWidth, r.height / el.naturalHeight));
  }, []);

  // A janela mudou de tamanho: o "ajustado" é outro, e com ele a porcentagem e o 100%.
  useEffect(() => {
    window.addEventListener("resize", medir);
    return () => window.removeEventListener("resize", medir);
  }, [medir]);

  const copiar = async () => {
    try {
      const blob = await (await fetch(src)).blob();
      // A área de transferência do Windows só aceita PNG de forma confiável: converte o resto.
      const png = blob.type === "image/png" ? blob : await paraPng(blob);
      await navigator.clipboard.write([new ClipboardItem({ [png.type]: png })]);
      toast.success("Imagem copiada.");
    } catch (e) {
      toast.error("Não deu para copiar a imagem", { description: errMsg(e) });
    }
  };

  const salvar = async () => {
    setSalvando(true);
    try {
      const destino = await chatApi.saveImage(image.mediaType, image.data, image.name || "imagem");
      if (destino) toast.success("Imagem salva.", { description: destino });
    } catch (e) {
      toast.error("Não deu para salvar a imagem", { description: errMsg(e) });
    } finally {
      setSalvando(false);
    }
  };

  const ampliado = zoom > 1.001;
  const porcento = Math.round(zoom * razaoAjuste * 100);

  return (
    <motion.div
      className="fixed inset-0 z-[80] flex flex-col"
      initial={{ opacity: 0 }}
      animate={{ opacity: 1 }}
      exit={{ opacity: 0 }}
      transition={{ duration: 0.18 }}
      role="dialog"
      aria-modal="true"
      aria-label={`Imagem ${index + 1} de ${total}: ${image.name || image.mediaType}`}
    >
      {/* Véu de vidro escurecido. `--shadow-color` é a tinta de sombra do tema (preta nos temas
          escuros, azulada no claro), então o escurecido acompanha o tema em vez de ser um preto
          cravado. O `backdrop-filter` aqui é legítimo: é UM contêiner de tela cheia. */}
      <div
        className="absolute inset-0 backdrop-blur-[6px]"
        style={{ background: "color-mix(in srgb, var(--shadow-color) 76%, transparent)" } as CSSProperties}
        onClick={fechar}
      />

      {/* Barra de ferramentas */}
      <motion.div
        className="glass-4 relative z-10 m-3 flex shrink-0 items-center gap-1.5 self-center rounded-2xl px-2 py-1.5"
        initial={{ opacity: 0, y: -12 }}
        animate={{ opacity: 1, y: 0 }}
        exit={{ opacity: 0, y: -8 }}
        transition={pop}
      >
        {total > 1 && (
          <>
            <IconButton icon={ChevronLeft} label="Imagem anterior (seta esquerda)" onClick={() => onNavigate(-1)} />
            <span className="tabular px-1 text-xs text-fg-2">
              {index + 1}/{total}
            </span>
            <IconButton icon={ChevronRight} label="Próxima imagem (seta direita)" onClick={() => onNavigate(1)} />
            <span className="mx-1 h-5 w-px bg-line" />
          </>
        )}
        <IconButton icon={ZoomOut} label="Diminuir (tecla -)" onClick={() => zoomPara(zoom / 1.4)} disabled={zoom <= LIMITE_ZOOM.min * 1.01} />
        <Tooltip content={`Clique para ${ampliado ? "ajustar à tela" : "ver em 100%"}. Duplo clique na imagem faz o mesmo.`}>
          <button
            type="button"
            onClick={() => (ampliado ? ajustar() : zoomPara(umParaUm > 1.01 ? umParaUm : 2))}
            className="tabular press h-7 min-w-[52px] rounded-md px-2 text-xs text-fg hover:bg-row-hover"
          >
            {porcento}%
          </button>
        </Tooltip>
        <IconButton icon={ZoomIn} label="Aumentar (tecla +)" onClick={() => zoomPara(zoom * 1.4)} disabled={zoom >= LIMITE_ZOOM.max * 0.99} />
        <IconButton icon={ampliado ? Scan : Maximize2} label={ampliado ? "Ajustar à tela (tecla 0)" : "Ver em 100%"} onClick={() => (ampliado ? ajustar() : zoomPara(umParaUm > 1.01 ? umParaUm : 2))} />
        <span className="mx-1 h-5 w-px bg-line" />
        <IconButton icon={Copy} label="Copiar imagem" onClick={() => void copiar()} />
        <IconButton icon={Save} label="Salvar imagem em arquivo" onClick={() => void salvar()} disabled={salvando} />
        <span className="mx-1 h-5 w-px bg-line" />
        <IconButton icon={X} label="Fechar (Esc)" onClick={fechar} />
      </motion.div>

      {/* Palco. O clique no vazio fecha; o clique na imagem, não (`stopPropagation` abaixo). */}
      <div
        ref={palco}
        className={cn("relative z-[5] flex min-h-0 flex-1 items-center justify-center overflow-hidden p-4 pb-8", ampliado ? "cursor-grab active:cursor-grabbing" : "cursor-zoom-in")}
        onPointerDown={onPointerDown}
        onDoubleClick={onDoubleClick}
        // Fecha só num clique de verdade no VAZIO: `detail === 1` descarta o primeiro clique de
        // um duplo clique, `arrastou` descarta o clique que encerra um arraste, e o teste do alvo
        // garante que não foi na imagem. O teste é "não é a <img>", e não "é o palco": os
        // invólucros da área útil e do zoom cobrem o palco inteiro, então o clique no vazio caía
        // neles e o visualizador nunca fechava.
        onClick={(e) => {
          if (arrastou.current) {
            arrastou.current = false;
            return;
          }
          if (e.detail === 1 && !(e.target instanceof HTMLImageElement)) fechar();
        }}
      >
        {/* Área útil: sem transformação nenhuma, é a régua de `medir()`. */}
        <div ref={area} className="relative flex h-full w-full items-center justify-center">
          {/* Invólucro do zoom: POR FORA da imagem com `layoutId` (ver o comentário do topo). */}
          <motion.div className="flex h-full w-full items-center justify-center" style={{ scale: escala, x: dx, y: dy }}>
            <motion.img
              ref={img}
              layoutId={image.id}
              src={src}
              alt={image.name || "Imagem da conversa"}
              onLoad={medir}
              draggable={false}
              onClick={(e) => e.stopPropagation()}
              className="max-h-full max-w-full rounded-md object-contain select-none"
              style={{ boxShadow: "var(--e-4)" }}
              transition={pop}
            />
          </motion.div>
        </div>
      </div>

      {/* Nome do arquivo e dicas de teclado. */}
      <div className="pointer-events-none absolute inset-x-0 bottom-2 z-10 flex justify-center">
        <div className="veil pointer-events-auto flex max-w-[86vw] items-center gap-2.5 rounded-full px-3 py-1 text-xs text-fg-2">
          <span className="ellipsis">{image.name || image.mediaType}</span>
          <span className="text-muted">·</span>
          <span className="text-muted whitespace-nowrap">roda = zoom · duplo clique = 100% · {total > 1 ? "setas = navegar · " : ""}Esc = fechar</span>
        </div>
      </div>
    </motion.div>
  );
}

/** Converte um blob de imagem em PNG (a área de transferência do Windows quer PNG). */
async function paraPng(blob: Blob): Promise<Blob> {
  const bitmap = await createImageBitmap(blob);
  const canvas = document.createElement("canvas");
  canvas.width = bitmap.width;
  canvas.height = bitmap.height;
  const ctx = canvas.getContext("2d");
  if (!ctx) throw new Error("sem contexto 2d para converter a imagem");
  ctx.drawImage(bitmap, 0, 0);
  bitmap.close();
  const png = await new Promise<Blob | null>((ok) => canvas.toBlob(ok, "image/png"));
  if (!png) throw new Error("falha ao converter a imagem para PNG");
  return png;
}

/* =============================================================================================
   Miniatura
   ============================================================================================= */

/**
 * Miniatura clicável de uma imagem do chat. É ela que carrega o `layoutId`, então é daqui que o
 * visualizador "cresce". Fica `invisible` enquanto a imagem dela está aberta — espaço mantido,
 * caixa mensurável, nenhuma cópia visível na tela (ver o comentário do topo).
 */
export function Thumb({ images, index, size = 64, className }: { images: ChatImage[]; index: number; size?: number; className?: string }) {
  const { open, activeId } = useImageViewer();
  const image = images[index];
  if (!image) return null;
  const aberta = activeId === image.id;
  return (
    <motion.button
      type="button"
      onClick={() => open(images, index)}
      title={`${image.name || image.mediaType} — clique para ampliar`}
      aria-label={`Ampliar ${image.name || "imagem"}`}
      whileHover={{ y: -2 }}
      whileTap={{ scale: 0.95 }}
      transition={snappy}
      className={cn(
        "relative shrink-0 cursor-zoom-in overflow-hidden rounded-sm border border-line bg-surface-2 transition-colors hover:border-acc-line",
        className,
      )}
      style={{ width: size, height: size }}
    >
      <motion.img
        layoutId={image.id}
        src={imageSrc(image)}
        alt={image.name || "Imagem anexada"}
        draggable={false}
        className={cn("h-full w-full object-cover", aberta && "invisible")}
        transition={pop}
      />
    </motion.button>
  );
}
