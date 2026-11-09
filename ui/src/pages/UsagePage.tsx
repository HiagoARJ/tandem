/**
 * ===== LUGAR DO PAINEL DE CONSUMO (leva 2) =====
 *
 * Marcador. Quem porta é o agente do painel.
 *
 * O QUE PORTAR: `ui-leptos/src/dashboard/` (mod.rs, charts.rs, limits.rs, tables.rs,
 * settings.rs, api.rs, fmt.rs, types.rs) e `ui-leptos/styles/dashboard.css`.
 *
 * CONTRATO QUE A FUNDAÇÃO OFERECE
 * - **paleta categórica**: use `--cat-1` a `--cat-8` (utilidades `text-cat-3`, `bg-cat-3`, ou
 *   `var(--cat-3)` em SVG). São 8 cores verificadas em 3:1 contra o vidro em TODOS os temas, e
 *   a variante do modo claro já está no bloco `tahoe[data-mode="light"]` do `styles.css`. Não
 *   invente cores de série: elas não sobreviveriam à troca de tema.
 * - eixo e grade: `--viz-axis` e `--viz-grid`. Trilha de barra: `--track`.
 * - semânticos de faixa: `levelColor(percent)` em `src/lib/format.ts` (os cortes 75/90 são os
 *   mesmos do Leptos).
 * - componentes prontos: `Meter` (barra com mola), `LimitRow`, `AnimatedNumber` /
 *   `AnimatedBytes` (número que conta), `GlassCard` + `CardHeader` + `StatTile`, `Segmented`
 *   (filtros), `Tooltip` (dica em portal — funciona dentro de SVG).
 * - **vidro**: `glass-2` no cartão do gráfico. **Nunca** em linha de tabela longa.
 * - movimento: barra/anel/número usam `dataBar` (mola 80/20, lenta de propósito); entrada de
 *   cartão usa `staggerCards(i)`; troca de filtro usa `AnimatePresence` + `viewSwap`.
 * - `useFx()` (em `src/stores/theme.ts`) diz se o nível de efeitos é `off` ou se o movimento está
 *   reduzido: com `reduced`, desenhe o gráfico no valor final em vez de animar a entrada.
 *
 * O backend mudou durante esta leva (agente das métricas). Campos novos a considerar no porte:
 * `Report.attribution`, `Report.cost`, `Report.by_identity`, `Report.primary_metric`;
 * `Sum.new_tokens` e `Sum.processed`; `Block.anchored` e `Block.source`; `IndexStatus` ganhou
 * `account/files_done/files_total/bytes_read/guessed_events/index_version`; existe um evento novo
 * `metrics-progress` com `{account, files_done, files_total, bytes_read}` durante a indexação; e
 * dois comandos novos, `metrics_diagnose` e `metrics_plan` (`metrics_reindex` agora aceita
 * `full: Option<bool>`). Nada foi renomeado nem removido.
 */

import { PieChart } from "lucide-react";
import { EmptyState } from "../components/Glass";

export function UsagePage() {
  return (
    <EmptyState
      icon={PieChart}
      title="Consumo"
      description="O painel de consumo ainda não foi portado para React."
      plain
      className="layer h-full justify-center"
    />
  );
}
