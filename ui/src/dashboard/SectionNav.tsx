/**
 * Índice de seções do Consumo: uma linha pregada no topo, com um atalho por seção e o resumo do
 * recorte (que leva de volta aos filtros).
 *
 * ===== POR QUE EXISTE =====
 * A página tem ~8.500 px e 23 seções; chegar em "Conversas" era rolar ~5.000 px sem nenhum ponto
 * de referência. Antes, quem fazia o papel de "âncora" era a barra de filtros, pregada no topo —
 * mas ela tem até quatro linhas, e a 900 px ocupava um quinto da tela o tempo todo, cobrindo o
 * título das seções. Este índice é UMA linha (rola na horizontal quando não cabe, nunca quebra),
 * e tira da barra de filtros a obrigação de ficar pregada.
 *
 * A seção atual acende sozinha conforme a rolagem (ver o efeito no componente), então o índice
 * também responde "onde estou".
 *
 * Teclado: são botões comuns; Tab percorre o índice, Enter rola até a seção e põe o foco no título
 * dela — sem o foco, o próximo Tab voltaria para o topo da página.
 */

import { Filter } from "lucide-react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { cn } from "../lib/cn";
import { useFx } from "../stores/theme";

export interface SecaoNav {
  id: string;
  rotulo: string;
}

/** Rola até a seção e entrega o foco ao título dela (ou à própria seção). */
export function irPara(id: string, suave: boolean): void {
  const alvo = document.getElementById(id);
  if (!alvo) return;
  alvo.scrollIntoView({ behavior: suave ? "smooth" : "auto", block: "start" });
  const titulo = alvo.querySelector<HTMLElement>("h2, h3") ?? alvo;
  if (!titulo.hasAttribute("tabindex")) titulo.setAttribute("tabindex", "-1");
  titulo.focus({ preventScroll: true });
}

/** O ancestral que de fato rola (o `<Page>`): é nele que se ouve a rolagem. */
function rolavel(el: HTMLElement): HTMLElement | null {
  for (let e = el.parentElement; e; e = e.parentElement) {
    const oy = getComputedStyle(e).overflowY;
    if (oy === "auto" || oy === "scroll") return e;
  }
  return null;
}

/**
 * `chave` muda quando as seções do DOM mudam (o relatório chegou, o filtro trocou). Sem ela a
 * primeira versão olhava só as seções que existiam no primeiro render — as do relatório ainda não
 * — e o índice ficava aceso em "Limites" com a tela em outro lugar.
 */
export function SectionNav({ secoes, resumo, chave }: { secoes: SecaoNav[]; resumo: ReactNode; chave?: unknown }) {
  const { reduced } = useFx();
  const [atual, setAtual] = useState<string | null>(secoes[0]?.id ?? null);
  const navRef = useRef<HTMLElement>(null);
  // Última seção pedida pelo índice. Só serve no FIM da página: as últimas seções são curtas e o
  // topo delas nunca chega à linha; sem isto, pedir "Exportar e alertas" acendia "Índice".
  const pedida = useRef<string | null>(null);
  // O cálculo também roda no clique: pedir uma seção que já está à vista (no fim da página) não
  // rola nada, então nenhum evento de rolagem chegaria para reacender o índice.
  const recalcular = useRef<() => void>(() => undefined);

  /**
   * Seção atual = a ÚLTIMA cujo topo já passou da linha logo abaixo do índice. É a regra que
   * coincide com o destino de um clique: o salto deixa o topo da seção a `scroll-mt-16` do topo,
   * logo abaixo do índice. A versão com `IntersectionObserver` ("a primeira seção visível numa
   * faixa") acendia a seção ANTERIOR depois de um salto, porque o rabo dela ainda estava na faixa.
   * No fim da página as últimas seções são curtas e nunca chegam à linha; aí vale a última.
   */
  useEffect(() => {
    const nav = navRef.current;
    const sc = nav ? rolavel(nav) : null;
    if (!nav || !sc) return;
    let raf = 0;
    const calcular = () => {
      raf = 0;
      if (sc.scrollTop + sc.clientHeight >= sc.scrollHeight - 2) {
        const p = pedida.current ? document.getElementById(pedida.current) : null;
        const r = p?.getBoundingClientRect();
        const visivel = !!r && r.top >= 0 && r.top < window.innerHeight;
        setAtual(visivel ? pedida.current : (secoes[secoes.length - 1]?.id ?? null));
        return;
      }
      // Folga de 40 px abaixo do índice: o salto deixa a seção a `scroll-mt-16` do topo, e com 24
      // px a margem medida era de 1 px — arredondamento bastava para acender a seção errada.
      const linha = nav.getBoundingClientRect().bottom + 40;
      let cur = secoes[0]?.id ?? null;
      for (const s of secoes) {
        const el = document.getElementById(s.id);
        if (el && el.getBoundingClientRect().top <= linha) cur = s.id;
      }
      setAtual(cur);
    };
    const aoRolar = () => {
      if (!raf) raf = requestAnimationFrame(calcular);
    };
    sc.addEventListener("scroll", aoRolar, { passive: true });
    recalcular.current = aoRolar;
    calcular();
    return () => {
      sc.removeEventListener("scroll", aoRolar);
      cancelAnimationFrame(raf);
    };
  }, [secoes, chave]);

  return (
    <nav
      ref={navRef}
      aria-label="Seções do Consumo"
      // Vidro aqui é legítimo: é um contêiner. `-mx-1 px-1` deixa o anel de foco do primeiro e do
      // último botão sem ser cortado pelo `overflow-x-auto`. A barra de rolagem fica escondida: a
      // 900 px ela era uma faixa a mais debaixo dos botões, e o último botão cortado na borda já diz
      // que há mais. Pelo teclado não faz falta: o foco rola o índice sozinho.
      // `z-20`: acima das colunas pregadas das tabelas (`z-10`), que vêm depois no documento e
      // por isso ganhavam o empate, passando por cima do índice. Fundo opaco: esta barra fica
      // sobre conteúdo rolando, e com o vidro translúcido os números de baixo vazavam por ela.
      className="glass-2 sticky top-0 z-20 -mx-1 flex bg-[var(--glass-tint)] min-w-0 items-center gap-1 overflow-x-auto rounded-lg px-1.5 py-1.5 whitespace-nowrap [scrollbar-width:none] [&::-webkit-scrollbar]:hidden"
    >
      {secoes.map((s) => (
        <button
          key={s.id}
          type="button"
          aria-current={atual === s.id ? "location" : undefined}
          onClick={() => {
            pedida.current = s.id;
            irPara(s.id, !reduced);
            recalcular.current();
          }}
          className={cn(
            "press shrink-0 cursor-pointer rounded-sm px-2.5 py-1 text-sm transition-colors",
            atual === s.id ? "bg-surface-4 font-medium text-fg" : "text-muted hover:bg-row-hover hover:text-fg-2",
          )}
        >
          {s.rotulo}
        </button>
      ))}
      <span className="flex-1" />
      {/* O recorte em vigor, sempre à vista — e o caminho de volta para mudá-lo. */}
      <button
        type="button"
        onClick={() => irPara("consumo-filtros", !reduced)}
        title="Ir para os filtros"
        // `sticky right-0` com fundo: as seções rolam por baixo e o recorte fica sempre inteiro.
        className="press sticky right-0 inline-flex shrink-0 cursor-pointer items-center gap-1.5 rounded-sm bg-[var(--glass-tint)] px-2.5 py-1 text-xs text-fg-2 hover:bg-surface-4"
      >
        <Filter size={12} />
        {resumo}
      </button>
    </nav>
  );
}
