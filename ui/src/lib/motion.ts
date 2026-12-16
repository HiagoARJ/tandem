/**
 * Receitas de movimento do Tandem — o lado JS dos tokens de `styles.css`.
 *
 * Regra geral: **mola para interação, curva para transição de conteúdo.**
 * - Mola (`type: "spring"`) no que o usuário empurra: aba que troca, painel que abre, botão,
 *   indicador que desliza. Mola interrompe bem: clicar duas vezes rápido não engasga.
 * - Curva (`duration` + `ease`) no que só aparece e desaparece: troca de visão, aviso, dica.
 *
 * A relação é sempre a mesma: quanto maior ou mais "dado" é o elemento, menor a rigidez.
 * Interface pequena e seca fica em 420–600; barra e anel de progresso em 60–90.
 *
 * Só anime `transform` e `opacity` (x, y, scale, rotate). `width`/`height` animados custam
 * layout a cada quadro — a exceção aceita é a barra de progresso, que é um elemento só.
 *
 * Movimento reduzido: NÃO trate aqui. `<MotionConfig reducedMotion>` em `App.tsx` já desliga
 * tudo de uma vez, e `useFx()` entrega o estado para quem precisar decidir no componente.
 */

import type { Transition, Variants } from "motion/react";

/* ---------------------------------------------------------------------------------------------
   Molas
   --------------------------------------------------------------------------------------------- */

/** Seca e rápida. Botão, interruptor, caixa de seleção, bolinha que desliza. */
export const snappy: Transition = { type: "spring", stiffness: 600, damping: 34 };

/** Padrão da casca. Indicador de aba ativa, pílula que desliza, `layoutId`. */
export const slide: Transition = { type: "spring", stiffness: 500, damping: 38 };

/** Painel flutuante: diálogo, menu de contexto, seletor de tema. */
export const pop: Transition = { type: "spring", stiffness: 380, damping: 30 };

/** Reflow de lista e de grade (`layout`), quando itens entram e saem. */
export const reflow: Transition = { type: "spring", stiffness: 300, damping: 30 };

/** Dado: barra de limite, anel, número. Lento de propósito, para dar para acompanhar. */
export const dataBar: Transition = { type: "spring", stiffness: 80, damping: 20 };

/* ---------------------------------------------------------------------------------------------
   Curvas
   --------------------------------------------------------------------------------------------- */

/** ease-out-expo. É a curva da casa: "chega" rápido e assenta. */
export const EASE_OUT = [0.16, 1, 0.3, 1] as const;

/** Troca de visão (aba para aba). Combina com `AnimatePresence mode="wait"`. */
export const viewSwap: Transition = { duration: 0.2, ease: EASE_OUT };

/** Coisa pequena que pisca na tela: dica, marca de seleção, aviso em linha. */
export const quick: Transition = { duration: 0.12 };

/** Texto que troca no lugar (título da aba, rótulo da barra de status). */
export const textSwap: Transition = { duration: 0.16 };

/* ---------------------------------------------------------------------------------------------
   Variantes prontas
   --------------------------------------------------------------------------------------------- */

/** Entrada de visão: sobe 10px, sai subindo 6px. */
export const viewVariants: Variants = {
  initial: { opacity: 0, y: 10 },
  animate: { opacity: 1, y: 0 },
  exit: { opacity: 0, y: -6 },
};

/** Painel flutuante: cresce de 0.97 e desce 10px ao sair. */
export const panelVariants: Variants = {
  initial: { opacity: 0, y: 16, scale: 0.97 },
  animate: { opacity: 1, y: 0, scale: 1 },
  exit: { opacity: 0, y: 10, scale: 0.98 },
};

/** Linha de lista entrando da esquerda (barra lateral, histórico). */
export const rowVariants: Variants = {
  initial: { opacity: 0, x: -8 },
  animate: { opacity: 1, x: 0 },
  exit: { opacity: 0, x: -16 },
};

/** Seção que abre e fecha em altura (conta recolhida, projeto expandido). */
export const collapseVariants: Variants = {
  initial: { opacity: 0, height: 0 },
  animate: { opacity: 1, height: "auto" },
  exit: { opacity: 0, height: 0 },
};

/* ---------------------------------------------------------------------------------------------
   Cascata
   --------------------------------------------------------------------------------------------- */

/**
 * Atraso em cascata por índice, com TETO. O teto é o que importa: sem ele, o 200º projeto da
 * barra lateral entraria 6 segundos depois do primeiro.
 *
 *     <motion.li transition={{ ...slide, delay: stagger(i) }} />
 */
export function stagger(index: number, passo = 0.03, teto = 0.24): number {
  return Math.min(index * passo, teto);
}

/** Cascata mais lenta, para poucos itens grandes (cartões de conta, cartões da tela inicial). */
export function staggerCards(index: number): number {
  return stagger(index, 0.05, 0.3);
}

/* ---------------------------------------------------------------------------------------------
   Gestos
   --------------------------------------------------------------------------------------------- */

/** Botão que afunda ao clicar. */
export const tap = { scale: 0.97 } as const;
/** Botão só de ícone: afunda mais, porque é pequeno e precisa de retorno visível. */
export const tapIcon = { scale: 0.92 } as const;
/** Chamada principal: cresce no hover. Use com parcimônia — um por tela. */
export const hoverGrow = { scale: 1.03 } as const;
