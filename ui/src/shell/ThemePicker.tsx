/**
 * Seletor de tema e de nível de efeitos, na barra de título.
 *
 * O que faz dele mais que um `<select>`:
 * - **prévia ao passar o mouse**: parando o ponteiro num tema, ele é aplicado na tela inteira,
 *   sem gravar nada; sair do menu volta ao escolhido. É o `previewTheme` do motor de temas;
 * - troca instantânea e animada: os tokens são variáveis CSS, então trocar `data-theme` repinta
 *   tudo no mesmo quadro — as transições de cor dos componentes fazem o resto;
 * - diz o que está acontecendo com a janela: mostra "Mica", "Acrylic" ou "sem vidro", porque é
 *   informação que o usuário quer quando o efeito não aparece.
 */

import { AnimatePresence, motion } from "motion/react";
import { Check, Palette, Sparkles } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { cn } from "../lib/cn";
import { panelVariants, pop, stagger } from "../lib/motion";
import { FX, THEMES, useTheme } from "../stores/theme";
import { IconButton } from "../components/Button";

/** Quanto o ponteiro precisa parar num tema para a prévia entrar. */
const PAUSA_PREVIA_MS = 260;
/** Fonte do menu, a mesma em todos os temas (a fonte padrão do Tandem). */
const FONTE_MENU = '"Segoe UI Variable Text", "Segoe UI", system-ui, sans-serif';

/** Três bolinhas com as cores do tema (a amostra do menu). */
function Swatch({ colors, active }: { colors: [string, string, string]; active: boolean }) {
  return (
    <span className={cn("flex h-7 w-7 shrink-0 items-center justify-center rounded-sm border", active ? "border-accent-text" : "border-line")}>
      <span className="relative block h-4 w-4">
        {colors.map((c, i) => (
          <span
            key={i}
            className="absolute h-2.5 w-2.5 rounded-full"
            // Três círculos sobrepostos em triângulo: dá para ler as três cores em 16px.
            style={{ background: c, left: i === 1 ? 6 : i === 2 ? 3 : 0, top: i === 2 ? 6 : 0, opacity: 0.95 }}
          />
        ))}
      </span>
    </span>
  );
}

export function ThemePicker() {
  const [open, setOpen] = useState(false);
  const [pos, setPos] = useState<{ x: number; y: number } | null>(null);
  const btn = useRef<HTMLDivElement>(null);
  const chosen = useTheme((s) => s.chosen);
  const fx = useTheme((s) => s.fx);
  const backdrop = useTheme((s) => s.backdrop);
  const setTheme = useTheme((s) => s.setTheme);
  const setFx = useTheme((s) => s.setFx);
  const previewTheme = useTheme((s) => s.previewTheme);
  /**
   * Prévia só com o menu ABERTO. Os itens continuam no DOM durante a animação de saída, e um
   * foco ou ponteiro que chegue neles nesse intervalo aplicaria a prévia com o menu já fechado
   * — sem ninguém para cancelar depois, o app ficava no tema errado.
   */
  const aberto = useRef(false);
  /**
   * A prévia só entra quando o ponteiro (ou o foco) PARA num tema. Aplicar a cada item
   * atravessado fazia a janela inteira piscar entre temas ao descer pela lista — pior ainda
   * com temas claros e escuros misturados e com os cenários animados montando e desmontando.
   * Voltar ao escolhido (`null`) é na hora. `alvo` é o tema pendente ou já em prévia: o mesmo
   * de novo não reinicia a espera.
   */
  const pendente = useRef<number | undefined>(undefined);
  const alvo = useRef<string | null>(null);
  const previa = (id: Parameters<typeof previewTheme>[0]) => {
    if (id !== null && id === alvo.current) return;
    window.clearTimeout(pendente.current);
    alvo.current = id;
    if (!aberto.current) return;
    if (id === null) return previewTheme(null);
    pendente.current = window.setTimeout(() => {
      if (aberto.current) previewTheme(id);
    }, PAUSA_PREVIA_MS);
  };

  /**
   * Fecha no Escape e no clique fora.
   *
   * A prévia é cancelada na LIMPEZA do efeito, não em cada caminho de fechamento. Assim ela
   * morre feche como feche: Escape, clique fora, clique de novo no botão da paleta (que o
   * `onDown` ignora de propósito, senão o menu reabriria) ou desmontagem. Cancelar só nos dois
   * primeiros deixava um buraco real: abrir o menu, passar o mouse por um tema e fechar pelo
   * botão deixava o app no tema que estava só sob o cursor, enquanto o marcado continuava sendo
   * o escolhido — e a única saída era escolher um tema de novo.
   *
   * Quando o fechamento vem de escolher um item, `setTheme` já rodou e `chosen` é o tema novo,
   * então o cancelamento aqui volta para ele: não desfaz a escolha.
   */
  useEffect(() => {
    if (!open) return;
    aberto.current = true;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        setOpen(false);
        // Teclado: o foco volta para o botão da paleta, não se perde no `body`.
        btn.current?.querySelector("button")?.focus();
      }
    };
    // Abre com o foco no tema marcado (dá para escolher só com setas e Enter). A prévia
    // acompanha o foco, como acompanha o mouse.
    const t = setTimeout(() => document.querySelector<HTMLElement>('[data-theme-menu] [role="menuitemradio"][aria-checked="true"]')?.focus(), 30);
    const onDown = (e: PointerEvent) => {
      if (!(e.target as Element | null)?.closest?.("[data-theme-menu], [data-theme-button]")) setOpen(false);
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("pointerdown", onDown);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("pointerdown", onDown);
      clearTimeout(t);
      window.clearTimeout(pendente.current);
      aberto.current = false;
      previewTheme(null);
    };
  }, [open, previewTheme]);

  const abrir = () => {
    const r = btn.current?.getBoundingClientRect();
    if (r) setPos({ x: Math.max(8, Math.min(window.innerWidth - 296, r.right - 288)), y: r.bottom + 8 });
    setOpen((v) => !v);
  };

  const backdropLabel = backdrop === "mica" ? "Mica" : backdrop === "acrylic" ? "Acrylic" : "sem vidro";

  return (
    <>
      <div ref={btn} data-theme-button className="flex">
        <IconButton icon={Palette} label={`Tema e efeitos (${backdropLabel})`} onClick={abrir} size={28} />
      </div>
      {createPortal(
        <AnimatePresence>
          {open && pos && (
            <motion.div
              data-theme-menu
              role="menu"
              aria-label="Tema e efeitos"
              className="glass-4 fixed z-[80] w-72 overflow-hidden rounded-2xl p-1.5"
              // Fonte FIXA: os temas trocam `--font-sans`, e a prévia mudava a largura do texto e a
              // altura dos itens. O item sob o ponteiro passava a ser outro sem o mouse se mexer,
              // ele aplicava outro tema, que mudava os tamanhos de novo — a janela piscava em laço.
              style={{ left: pos.x, top: pos.y, fontFamily: FONTE_MENU }}
              variants={panelVariants}
              initial="initial"
              animate="animate"
              exit="exit"
              transition={pop}
              // Sair do menu inteiro cancela a prévia; sair de um item para o outro não.
              onPointerLeave={() => previa(null)}
              // ↑/↓ andam pelos itens (temas e efeitos), Home/End vão às pontas, Tab fecha.
              onKeyDown={(e) => {
                const itens = [...e.currentTarget.querySelectorAll<HTMLElement>('[role="menuitemradio"]')];
                const i = itens.indexOf(document.activeElement as HTMLElement);
                const ir = (n: number) => itens[(n + itens.length) % itens.length]?.focus();
                if (e.key === "ArrowDown") ir(i + 1);
                else if (e.key === "ArrowUp") ir(i - 1);
                else if (e.key === "Home") ir(0);
                else if (e.key === "End") ir(itens.length - 1);
                else if (e.key === "Tab") setOpen(false);
                else return;
                if (e.key !== "Tab") e.preventDefault();
              }}
            >
              <div className="px-2 pt-1 pb-1.5 text-2xs font-semibold tracking-wide text-muted uppercase">Tema</div>
              {/* 31 temas não cabem na altura da janela: só a lista rola, "Efeitos" fica à vista. */}
              <div className="-mr-1 max-h-[min(56vh,520px)] overflow-y-auto pr-1">
                {THEMES.map((t, i) => {
                  const ativo = t.id === chosen;
                  return (
                    <motion.button
                      key={t.id}
                      role="menuitemradio"
                      aria-checked={ativo}
                      type="button"
                      initial={{ opacity: 0, x: -6 }}
                      animate={{ opacity: 1, x: 0 }}
                      transition={{ delay: stagger(i, 0.025, 0.15) }}
                      // `pointermove`, e não `pointerenter`: só movimento DE VERDADE do mouse
                      // pede prévia. Um item que chega embaixo do ponteiro porque a lista
                      // mudou não dispara nada.
                      onPointerMove={() => previa(t.id)}
                      onFocus={() => previa(t.id)}
                      onClick={() => {
                        setTheme(t.id);
                        setOpen(false);
                      }}
                      title={t.hint}
                      className={cn(
                        // Altura fixa e descrição numa linha: nenhum tema muda o tamanho do item.
                        "flex h-[46px] w-full items-center gap-2.5 rounded-md px-2 text-left transition-colors",
                        ativo ? "bg-row-active" : "hover:bg-row-hover",
                      )}
                    >
                      <Swatch colors={t.swatch} active={ativo} />
                      <span className="min-w-0 flex-1 leading-tight">
                        <span className="block truncate text-base font-medium text-fg">{t.name}</span>
                        <span className="block truncate text-2xs text-muted">{t.hint}</span>
                      </span>
                      {ativo && <Check size={14} className="shrink-0 text-accent-text" />}
                    </motion.button>
                  );
                })}
              </div>

              <div className="mt-1.5 border-t border-line px-2 pt-2 pb-1.5 text-2xs font-semibold tracking-wide text-muted uppercase">
                Efeitos
              </div>
              {FX.map((f) => {
                const ativo = f.id === fx;
                return (
                  <button
                    key={f.id}
                    role="menuitemradio"
                    aria-checked={ativo}
                    type="button"
                    onClick={() => setFx(f.id)}
                    className={cn(
                      "flex w-full items-center gap-2.5 rounded-md px-2 py-1.5 text-left transition-colors",
                      ativo ? "bg-row-active" : "hover:bg-row-hover",
                    )}
                  >
                    <span className={cn("flex h-7 w-7 shrink-0 items-center justify-center rounded-sm border", ativo ? "border-accent-text text-accent-text" : "border-line text-muted")}>
                      <Sparkles size={14} strokeWidth={f.id === "full" ? 2.2 : f.id === "subtle" ? 1.8 : 1.4} />
                    </span>
                    <span className="min-w-0 flex-1">
                      <span className="block text-base font-medium text-fg">{f.name}</span>
                      <span className="block text-2xs text-muted">{f.hint}</span>
                    </span>
                    {ativo && <Check size={14} className="shrink-0 text-accent-text" />}
                  </button>
                );
              })}

              <div className="mt-1 border-t border-line px-2 py-1.5 text-2xs text-muted">
                Janela: <span className="text-fg-2">{backdropLabel}</span>
                {backdrop === "none" && " — o Windows não ofereceu Mica nem Acrylic, ou os efeitos estão desligados."}
              </div>
            </motion.div>
          )}
        </AnimatePresence>,
        document.body,
      )}
    </>
  );
}
