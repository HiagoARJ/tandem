/**
 * Cena animada dos temas que têm uma: a Constelação e os 25 temas da coleção, todos trazidos do
 * OpenShark. Fica num contêiner fixo ATRÁS da interface (`.theme-scene`), entre o fundo opaco da
 * janela e os painéis de vidro, que nesses temas afinam para a cena aparecer.
 *
 * Três jeitos de desenhar, do mais barato ao mais caro:
 * - **CSS** (23 temas): oito `<i>` vazios que o `themes-scenes.css` desenha e anima, um bloco por
 *   tema. Só `transform` e `opacity` animados, então o compositor faz tudo sem repintar.
 * - **React** (Abissal e Synthwave): marcação própria (raios, bolhas e o tubarão; sol, estrelas e
 *   a grade em perspectiva), ainda animada só por CSS.
 * - **canvas** (Constelação): as partículas seguem o cursor, o que o CSS não faz. Custo baixo de
 *   propósito: 80 pontos, um quadro por `requestAnimationFrame`, parado com a janela escondida.
 *
 * Com o nível de efeitos "off" nenhuma cena monta (e a janela volta ao fundo sólido do tema); com
 * movimento reduzido o CSS tira as animações e o canvas desenha um quadro só.
 */

import { useEffect, useRef, type CSSProperties, type ReactNode } from "react";
import { createPortal } from "react-dom";
import type { ThemeId } from "../lib/types";
import { useTheme } from "../stores/theme";

/** Temas cuja cena é só CSS, desenhada nos oito `<i>` (ver `themes-scenes.css`). */
const CENA_CSS = new Set<ThemeId>([
  "liquid",
  "boreal",
  "ferrugem",
  "terminal",
  "bento",
  "brutal",
  "papel",
  "holo",
  "argila",
  "noir",
  "musgo",
  "blueprint",
  "deco",
  "gelo",
  "pixel",
  "memphis",
  "relevo",
  "cosmos",
  "mesh",
  "sakura",
  "turbo",
  "suico",
  "lousa",
]);

/** Pseudoaleatório fixo: estrelas, bolhas e raios nascem sempre nos mesmos lugares. */
function rand(seed: number): number {
  const x = Math.sin(seed * 127.1) * 43758.5453;
  return x - Math.floor(x);
}

export function ThemeScene() {
  const theme = useTheme((s) => s.theme);
  const fx = useTheme((s) => s.fx);
  if (fx === "off") return null;

  let cena: ReactNode;
  if (theme === "constellation") cena = <Constelacao />;
  else if (theme === "abissal") cena = <Abissal />;
  else if (theme === "synthwave") cena = <Synthwave />;
  else if (CENA_CSS.has(theme)) cena = Array.from({ length: 8 }, (_, i) => <i key={i} />);
  else return null;

  // Portal no `body`: fora de qualquer contexto de empilhamento do app, o `z-index: -10` do
  // `.theme-scene` põe a cena logo acima do fundo da janela e abaixo de tudo o mais. O `key`
  // remonta a cena na troca de tema, para as animações recomeçarem do primeiro quadro.
  return createPortal(
    <div key={theme} aria-hidden className="theme-scene">
      {cena}
    </div>,
    document.body,
  );
}

/** Fundo do mar: brilho bioluminescente, raios de luz, bolhas subindo e um tubarão ao longe. */
function Abissal() {
  return (
    <>
      <div className="abyss-glow" />
      <div className="abyss-rays">
        {[0, 1, 2, 3, 4].map((i) => (
          <span key={i} style={{ left: `${8 + i * 19}%`, animationDelay: `${-i * 2.3}s`, width: `${90 + rand(i + 1) * 120}px` }} />
        ))}
      </div>
      <svg className="abyss-shark" viewBox="0 0 200 80">
        <path d="M5 42 C30 20 80 14 120 24 L135 4 L142 26 C160 30 175 36 182 40 L198 22 L192 44 L198 62 L180 48 C150 60 90 66 50 56 L40 70 L36 54 C22 52 10 48 5 42Z" />
      </svg>
      {Array.from({ length: 22 }, (_, i) => {
        const tam = 4 + rand(i + 10) * 12;
        return (
          <span
            key={i}
            className="abyss-bubble"
            style={
              {
                left: `${rand(i + 30) * 100}%`,
                width: tam,
                height: tam,
                animationDuration: `${9 + rand(i + 50) * 12}s`,
                animationDelay: `${-rand(i + 70) * 20}s`,
                "--sway": `${(rand(i + 90) - 0.5) * 80}px`,
              } as CSSProperties
            }
          />
        );
      })}
    </>
  );
}

/** Pôr do sol retrô: céu com estrelas, sol listrado e a grade neon correndo para o horizonte. */
function Synthwave() {
  return (
    <>
      <div className="synth-stars">
        {Array.from({ length: 40 }, (_, i) => (
          <span key={i} style={{ left: `${rand(i + 3) * 100}%`, top: `${rand(i + 40) * 48}%`, animationDelay: `${-rand(i + 80) * 4}s` }} />
        ))}
      </div>
      <div className="synth-glow" />
      <div className="synth-sun" />
      <div className="synth-floor">
        <div className="synth-grid" />
      </div>
      <div className="synth-fade" />
    </>
  );
}

/** Partículas ligadas por linhas; as perto do cursor acendem e são puxadas de leve. */
function Constelacao() {
  const ref = useRef<HTMLCanvasElement>(null);
  const parado = useTheme((s) => s.motion === "reduced");

  useEffect(() => {
    const canvas = ref.current;
    const ctx = canvas?.getContext("2d");
    if (!canvas || !ctx) return;
    let w = 0;
    let h = 0;
    let raf = 0;
    const mouse = { x: -999, y: -999 };
    const pts = Array.from({ length: 80 }, (_, i) => ({
      x: rand(i + 1),
      y: rand(i + 200),
      vx: (rand(i + 400) - 0.5) * 0.00035,
      vy: (rand(i + 600) - 0.5) * 0.00035,
      r: 0.8 + rand(i + 800) * 1.6,
    }));

    const ajustar = () => {
      const dpr = devicePixelRatio || 1;
      w = innerWidth;
      h = innerHeight;
      canvas.width = w * dpr;
      canvas.height = h * dpr;
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      if (parado) quadro();
    };
    const mover = (e: PointerEvent) => {
      mouse.x = e.clientX;
      mouse.y = e.clientY;
    };
    const quadro = () => {
      ctx.clearRect(0, 0, w, h);
      for (const p of pts) {
        p.x = (p.x + p.vx + 1) % 1;
        p.y = (p.y + p.vy + 1) % 1;
      }
      for (let i = 0; i < pts.length; i++) {
        const a = pts[i]!;
        let ax = a.x * w;
        let ay = a.y * h;
        const perto = Math.max(0, 1 - Math.hypot(ax - mouse.x, ay - mouse.y) / 180);
        ax += (mouse.x - ax) * perto * 0.08;
        ay += (mouse.y - ay) * perto * 0.08;
        for (let j = i + 1; j < pts.length; j++) {
          const b = pts[j]!;
          const d = Math.hypot(ax - b.x * w, ay - b.y * h);
          if (d < 130) {
            ctx.strokeStyle = `rgba(140,155,255,${(1 - d / 130) * (0.16 + perto * 0.5)})`;
            ctx.lineWidth = 1;
            ctx.beginPath();
            ctx.moveTo(ax, ay);
            ctx.lineTo(b.x * w, b.y * h);
            ctx.stroke();
          }
        }
        ctx.fillStyle = `rgba(200,208,255,${0.55 + perto * 0.45})`;
        ctx.beginPath();
        ctx.arc(ax, ay, a.r + perto * 1.5, 0, Math.PI * 2);
        ctx.fill();
      }
      if (!parado && !document.hidden) raf = requestAnimationFrame(quadro);
    };
    const visibilidade = () => {
      cancelAnimationFrame(raf);
      if (!parado && !document.hidden) raf = requestAnimationFrame(quadro);
    };

    ajustar();
    raf = requestAnimationFrame(quadro);
    addEventListener("resize", ajustar);
    addEventListener("pointermove", mover, { passive: true });
    document.addEventListener("visibilitychange", visibilidade);
    return () => {
      cancelAnimationFrame(raf);
      removeEventListener("resize", ajustar);
      removeEventListener("pointermove", mover);
      document.removeEventListener("visibilitychange", visibilidade);
    };
  }, [parado]);

  return (
    <>
      <div className="constellation-glow" />
      <canvas ref={ref} className="h-full w-full" />
    </>
  );
}
