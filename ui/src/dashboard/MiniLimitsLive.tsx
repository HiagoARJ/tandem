/**
 * Mini-barras de limite da **barra de status**, na versão rica do painel de consumo.
 *
 * Substitui o `<MiniLimits>` de `components/Meter.tsx`, que lia o `AccountView.limits` — ou seja,
 * só o cache do CLI. Esta versão lê o mesmo `metrics_limits` dos cartões do painel, e por isso
 * sabe três coisas que a outra não sabia:
 *
 * 1. **a origem do número** — `source = "live"` é um `rate_limit_event` de uma conversa aberta
 *    agora; `cache` é o que o Claude Code gravou no `.claude.json` e pode estar velho (um ponto
 *    aceso ao lado da barra marca o ao vivo);
 * 2. **a projeção** — ritmo em %/h e a hora em que chega a 100%, com aviso quando vai estourar
 *    antes do reset (aí a barra de status mostra o triângulo, que é a única coisa que o usuário
 *    precisa ver sem abrir nada);
 * 3. **a idade do dado** — um relógio quando passou de 5 min desde a última medição.
 *
 * Enquanto não há dado rico da conta, o componente desenha o `fallback` que quem usa passar (a
 * barra de status passa o `<MiniLimits>` com o cache do CLI). Antes ele devolvia `null` e quem
 * usava tinha que decidir sozinho qual dos dois montar — e foi essa decisão do lado de fora que
 * escondeu o bug de "sem dados de limite": ver o comentário de `store.ts`.
 *
 * O componente **não** liga mais o hub de métricas: o hub sobe na importação de `store.ts`, no
 * boot. Ligar daqui era justamente o que fazia ele nunca ligar.
 */

import { Clock, TriangleAlert } from "lucide-react";
import type { ReactNode } from "react";
import { cn } from "../lib/cn";
import { levelColor, resetIn } from "../lib/format";
import { Meter } from "../components/Meter";
import { Tooltip } from "../components/Tooltip";
import * as fmt from "./fmt";
import { estadoJanela, sourceText } from "./LimitCards";
import { useAccountLimits, useMetrics } from "./store";
import { findWindow, type AccountLimits, type WindowView } from "./types";

/**
 * Uma mini-barra: rótulo curto, barra, % e o ponto de "ao vivo".
 *
 * O estado vem de `estadoJanela`, a MESMA função dos cartões do painel — cartão e barra não têm
 * como discordar. Duas regras que a auditoria trouxe:
 * - **janela expirada** mostra `5h —` com a trilha vazia, e não o % de uma janela que já acabou
 *   (a barra mostrava `5h 48%` duas horas depois do reset);
 * - **o ponto verde só acende com medição recente**: antes ele aparecia junto do relógio de
 *   "desatualizado", e os dois juntos se contradiziam.
 */
function Mini({ w, agora }: { w: WindowView; agora: number }) {
  const e = estadoJanela(w, agora);
  const aviso = e.tom === "danger";
  return (
    <Tooltip
      content={
        <>
          <div className="font-semibold">
            {w.label}: {e.expirada ? "reiniciou" : fmt.pctOf(w.percent)}
          </div>
          <div className={cn("mt-0.5", aviso ? "font-medium text-danger-text" : "text-fg-2")}>{e.veredito}</div>
          {!e.expirada && <div className="text-muted">{resetIn(w.resets_at)}</div>}
          <div className="text-muted">
            medido {fmt.when(w.measured_ms)} · {sourceText(w)}
          </div>
          {e.detalhe && <div className="text-muted">{e.detalhe}</div>}
        </>
      }
    >
      <span className={cn("inline-flex items-center gap-1.5 text-xs", e.expirada && "opacity-60")}>
        <span className="text-muted">{w.short}</span>
        {e.expirada ? (
          <span className="h-[5px] w-[54px] shrink-0 rounded-full border border-dashed border-line-strong" aria-label={`${w.label}: reiniciou`} />
        ) : (
          <Meter percent={w.percent} className="w-[54px] shrink-0" height={5} label={w.label} animated={false} />
        )}
        <span className="tabular min-w-[30px]" style={{ color: !e.expirada && w.percent >= 75 ? levelColor(w.percent) : undefined }}>
          {e.expirada ? "—" : fmt.pctOf(w.percent)}
        </span>
        {e.fresca && w.source === "live" && <span className="h-1.5 w-1.5 shrink-0 rounded-full bg-ok-text" aria-label="ao vivo" />}
        {aviso && <TriangleAlert size={11} strokeWidth={2.5} className="shrink-0 text-danger-text" aria-label="vai estourar antes do reset" />}
      </span>
    </Tooltip>
  );
}

/**
 * Mini-barras de uma conta, a partir da medição do módulo de métricas.
 *
 * `fallback` é desenhado enquanto não há dado rico desta conta (a primeira leitura ainda não
 * voltou, ou a conta nunca foi medida). Sem `fallback`, nada é desenhado — mesmo comportamento
 * de antes.
 */
export function MiniLimitsLive({ account, className, fallback = null }: { account: string; className?: string; fallback?: ReactNode }) {
  const l = useAccountLimits(account);
  const agora = useMetrics((s) => s.now);

  if (!l) return <>{fallback}</>;

  // Só 5h e semanal na barra de status: as semanais por modelo não caberiam, e estão no painel.
  const itens = [findWindow(l, "five_hour"), findWindow(l, "seven_day")].filter((w): w is WindowView => !!w);
  if (!itens.length) return <>{fallback}</>;

  return (
    <span className={cn("inline-flex items-center gap-3", className)}>
      {itens.map((w) => (
        <Mini key={w.kind} w={w} agora={agora} />
      ))}
      {/* "Desatualizado" vira só um relógio: a barra de status tem largura curta, e numa janela
          de 900 px a palavra por extenso empurrava o tema para fora da tela. A explicação
          inteira continua na dica. */}
      {l.stale && (
        <Tooltip content={`Limites desatualizados: última medição ${fmt.ageMin(l.age_min)}. Abra uma conversa nesta conta para o CLI atualizar o cache.`}>
          <span className="inline-flex items-center text-warn-text" aria-label="limites desatualizados">
            <Clock size={11} strokeWidth={2.5} />
          </span>
        </Tooltip>
      )}
    </span>
  );
}

/**
 * Resumo de uma linha para as contas que **não** são a ativa: "5h 42% · sem 11%".
 *
 * Devolve `null` (e não "—") quando não há dado: a barra de status já tem o caminho simples para
 * esse caso, e um traço solto por conta só faria ruído.
 */
export function compactLimits(l: AccountLimits | undefined): string | null {
  if (!l?.has_data) return null;
  const f = findWindow(l, "five_hour");
  const w = findWindow(l, "seven_day");
  const partes = [f && `5h ${fmt.pctOf(f.percent)}`, w && `sem ${fmt.pctOf(w.percent)}`].filter(Boolean);
  return partes.length ? partes.join(" · ") : null;
}

/** A conta tem alguma janela projetada para estourar antes do reset? (ícone de aviso na barra) */
export function willOverflow(l: AccountLimits | undefined, agora: number): boolean {
  // Mesma regra do cartão e da mini-barra: o veredito "danger" de `estadoJanela`.
  return !!l?.windows.some((w) => estadoJanela(w, agora).tom === "danger");
}
