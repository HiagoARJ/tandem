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
 * 3. **a idade do dado** — "desatualizado" quando passou de 5 min desde a última medição.
 *
 * Se o módulo de métricas ainda não respondeu, o componente devolve `null` e quem usa cai de
 * volta no caminho simples — a barra de status nunca fica vazia por causa daqui.
 */

import { Clock, TriangleAlert } from "lucide-react";
import { useEffect } from "react";
import { cn } from "../lib/cn";
import { levelColor, resetIn } from "../lib/format";
import { Meter } from "../components/Meter";
import { Tooltip } from "../components/Tooltip";
import * as fmt from "./fmt";
import { projectionText, sourceText } from "./LimitCards";
import { iniciarMetricsHub, useMetrics } from "./store";
import { findWindow, type AccountLimits, type WindowView } from "./types";

/** Uma mini-barra: rótulo curto, barra, % e o ponto de "ao vivo". */
function Mini({ w, agora }: { w: WindowView; agora: number }) {
  const { texto, aviso } = projectionText(w, agora);
  const expirada = w.projection?.expired ?? false;
  return (
    <Tooltip
      content={
        <>
          <div className="font-semibold">
            {w.label}: {fmt.pctOf(w.percent)}
          </div>
          <div className="text-muted">{resetIn(w.resets_at)}</div>
          <div className="text-muted">
            medido {fmt.when(w.measured_ms)} · {sourceText(w)}
          </div>
          {texto && <div className={cn("mt-1", aviso && "font-medium text-danger-text")}>{texto}</div>}
        </>
      }
    >
      <span className={cn("inline-flex items-center gap-1.5 text-xs", expirada && "opacity-55")}>
        <span className="text-muted">{w.short}</span>
        <Meter percent={w.percent} className="w-[54px] shrink-0" height={5} label={w.label} animated={false} />
        <span className="tabular min-w-[30px]" style={{ color: w.percent >= 75 ? levelColor(w.percent) : undefined }}>
          {fmt.pctOf(w.percent)}
        </span>
        {w.source === "live" && (
          // Ponto aceso = o número é de agora. É a informação que a versão antiga não tinha.
          <span className="h-1.5 w-1.5 shrink-0 rounded-full bg-ok-text" aria-label="ao vivo" />
        )}
        {aviso && <TriangleAlert size={11} strokeWidth={2.5} className="shrink-0 text-danger-text" aria-label="vai estourar antes do reset" />}
      </span>
    </Tooltip>
  );
}

/**
 * Mini-barras de uma conta. `null` enquanto o módulo de métricas não tiver dado dessa conta.
 *
 * Também é quem **liga o hub de métricas**: a barra de status fica montada enquanto a janela
 * existe, então é o lugar natural para a assinatura dos eventos começar, sem mexer no `App.tsx`.
 */
export function MiniLimitsLive({ account, className }: { account: string; className?: string }) {
  useEffect(() => iniciarMetricsHub(), []);
  const limites = useMetrics((s) => s.limits);
  const agora = useMetrics((s) => s.now);
  const l: AccountLimits | undefined = limites.find((x) => x.account === account);

  if (!l || !l.has_data) return null;

  // Só 5h e semanal na barra de status: as semanais por modelo não caberiam, e estão no painel.
  const itens = [findWindow(l, "five_hour"), findWindow(l, "seven_day")].filter((w): w is WindowView => !!w);
  if (!itens.length) return null;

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
  return !!l?.windows.some((w) => projectionText(w, agora).aviso);
}
