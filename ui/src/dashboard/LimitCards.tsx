/**
 * Cartões de limite por conta (topo do painel) e o estado de janela que a barra de status também
 * usa.
 *
 * Porte de `ui-leptos/src/dashboard/limits.rs`: 5h, semanais (todos os modelos, Opus, Sonnet,
 * apps, Cowork), ritmo em %/h, previsão de 100%, aviso de estouro antes do reset, créditos
 * extras, divisão da semana por superfície e idade do dado.
 *
 * ===== A PERGUNTA QUE ESTES CARTÕES RESPONDEM =====
 * "Quanto ainda tenho, e vou estourar antes do reset?" — em 2 segundos. A auditoria de
 * usabilidade (scratchpad, `AUDITORIA-CONSUMO.md`) achou três jeitos em que a versão anterior
 * respondia ERRADO ou escondia a resposta, e este arquivo foi reorganizado em volta deles:
 *
 * 1. **Janela que já reiniciou mostrava o % velho como atual** ("Sessão (5h) 48%" com a barra
 *    cheia, e "janela já reiniciou" em letra miúda embaixo). Agora ela é um estado próprio: barra
 *    vazia, sem o número, e a frase "reiniciou às 22:49 · sem medição da janela nova".
 * 2. **"Ao vivo" acendia para número de duas horas atrás**, junto com o selo "desatualizado".
 *    "Ao vivo" dizia DE ONDE veio o número; quem lê entende SE é de agora. Agora o selo verde só
 *    aparece com medição recente; fora isso a janela mostra a idade ("há 2 h"), e a origem fica na
 *    dica.
 * 3. **O veredito era a terceira linha, em texto pequeno**, depois de "Ritmo 2,2%/h (recente)".
 *    Agora cada cartão ABRE com a frase-veredito da janela mais apertada, e cada janela diz quanto
 *    resta. O ritmo virou detalhe.
 *
 * Toda decisão de estado sai de UMA função, [`estadoJanela`], que a barra de status também usa —
 * assim cartão e barra não têm como discordar.
 */

import { motion } from "motion/react";
import { Activity, CircleAlert, CircleCheck, Clock, FlaskConical, Hourglass, Radio, RotateCcw, TriangleAlert, Wallet, type LucideIcon } from "lucide-react";
import type { CSSProperties } from "react";
import { cn } from "../lib/cn";
import { levelColor, resetIn } from "../lib/format";
import { staggerCards } from "../lib/motion";
import { Badge, Dot } from "../components/Badge";
import { GlassCard, SkeletonRows } from "../components/Glass";
import { Meter } from "../components/Meter";
import { Tooltip } from "../components/Tooltip";
import * as fmt from "./fmt";
import { useMetrics } from "./store";
import { kindOrder, type AccountLimits, type WindowView } from "./types";

/**
 * Medição mais velha que isso deixa de ser "ao vivo" e passa a mostrar a idade. É o mesmo corte
 * do backend (`STALE_MIN` em `commands/metrics.rs`), para o selo e o `stale` concordarem.
 */
export const FRESCO_MIN = 5;

/* =============================================================================================
   Estado de uma janela — a fonte única de cartão e barra de status
   ============================================================================================= */

export type TomVeredito = "danger" | "warn" | "ok" | "neutral";

export interface EstadoJanela {
  /** A janela reiniciou depois da última medição: o % guardado é de uma janela que acabou. */
  expirada: boolean;
  /** Medida há menos de [`FRESCO_MIN`] minutos. Só então "ao vivo" pode acender. */
  fresca: boolean;
  /** Idade da medição em minutos. */
  idadeMin: number;
  /** Quanto resta da janela, em pontos. `null` quando expirada (não se sabe). */
  restante: number | null;
  /** A resposta curta: o que vai acontecer com esta janela. */
  veredito: string;
  tom: TomVeredito;
  /** Detalhe técnico (ritmo, de onde veio a projeção). Pode ser vazio. */
  detalhe: string;
}

/** "22:49" / "ter 19:00" do reset, ou vazio. */
function quandoReset(w: WindowView): string {
  const ms = w.resets_at ? Date.parse(w.resets_at) : NaN;
  return Number.isNaN(ms) ? "" : fmt.when(ms);
}

/**
 * O estado de uma janela, decidido UMA vez.
 *
 * As saídas, na ordem em que são decididas:
 * 1. **expirada** — reiniciou depois da leitura; não se sabe o uso da janela nova;
 * 2. **sem ritmo** — uma medição só: dá para dizer quanto resta, não para onde vai;
 * 3. **sem consumo** desde a última leitura;
 * 4. **leitura velha** — no ritmo de então já teria batido 100%: o número parou de valer;
 * 5. **estoura antes do reset** — o aviso que interessa, com quanto tempo antes;
 * 6. **chega ao reset com folga** — e quanto deve estar usado quando virar.
 */
export function estadoJanela(w: WindowView, agora: number): EstadoJanela {
  const idadeMin = Math.max(0, (agora - w.measured_ms) / 60_000);
  const fresca = w.measured_ms > 0 && idadeMin < FRESCO_MIN;
  const p = w.projection;
  const reset = quandoReset(w);
  const restante = Math.max(0, 100 - w.percent);
  const base = { fresca, idadeMin, detalhe: "" };

  if (p?.expired) {
    return {
      ...base,
      expirada: true,
      restante: null,
      tom: "neutral",
      veredito: reset ? `Reiniciou ${reset} · ainda sem medição da janela nova` : "Reiniciou · ainda sem medição da janela nova",
      detalhe: `Antes do reset estava em ${fmt.pctOf(w.percent)}. Uma conversa nesta conta pelo Tandem mede de novo.`,
    };
  }

  const rate = p ? (p.recent_rate ?? p.avg_rate) : null;
  const tipo = p?.recent_rate != null ? "recente" : "média da janela";
  const detalheRitmo = rate != null ? `Ritmo ${fmt.dec(rate, 1)}%/h (${tipo})` : "";

  if (rate == null) {
    return { ...base, expirada: false, restante, tom: "neutral", veredito: `Restam ${fmt.pctOf(restante)} · só uma medição, ainda sem ritmo para projetar` };
  }
  if (rate <= 0) {
    return { ...base, expirada: false, restante, tom: "ok", veredito: `Restam ${fmt.pctOf(restante)} · sem consumo desde a última leitura`, detalhe: detalheRitmo };
  }

  const eta = p?.hits_100_at ? Date.parse(p.hits_100_at) : NaN;
  if (!Number.isNaN(eta) && eta < agora) {
    return {
      ...base,
      expirada: false,
      restante,
      tom: "warn",
      veredito: "Leitura velha: no ritmo daquela hora, já teria chegado a 100%",
      detalhe: `${detalheRitmo} · uma conversa nesta conta pelo Tandem mede de novo`,
    };
  }
  if (p?.hits_before_reset && !Number.isNaN(eta)) {
    const resetMs = w.resets_at ? Date.parse(w.resets_at) : NaN;
    const antes = Number.isNaN(resetMs) ? "" : `, ${fmt.dur((resetMs - eta) / 60_000)} antes do reset`;
    return { ...base, expirada: false, restante, tom: "danger", veredito: `Vai a 100% ${fmt.when(eta)}${antes}`, detalhe: detalheRitmo };
  }

  // Não estoura: quanto deve estar usado quando a janela virar.
  const noReset = p?.hours_to_reset != null ? Math.min(99, w.percent + rate * Math.max(0, p.hours_to_reset)) : null;
  return {
    ...base,
    expirada: false,
    restante,
    tom: "ok",
    veredito:
      noReset != null
        ? `Restam ${fmt.pctOf(restante)} · no ritmo atual, chega ao reset com ~${fmt.pctOf(noReset)} usados`
        : `Restam ${fmt.pctOf(restante)} · não estoura antes do reset`,
    detalhe: detalheRitmo,
  };
}

/** Prioridade de exibição do veredito: o que exige ação primeiro. */
const PESO: Record<TomVeredito, number> = { danger: 3, warn: 2, ok: 1, neutral: 0 };

const ICONE: Record<TomVeredito, LucideIcon> = { danger: TriangleAlert, warn: Hourglass, ok: CircleCheck, neutral: RotateCcw };

const COR: Record<TomVeredito, string> = {
  danger: "text-danger-text",
  warn: "text-warn-text",
  ok: "text-ok-text",
  neutral: "text-fg-2",
};

/** Explicação da origem do número de uma janela. */
export function sourceText(w: WindowView): string {
  return w.source === "live"
    ? "ao vivo: veio de um rate_limit_event de uma conversa aberta agora"
    : "cache do CLI: o valor que o Claude Code gravou no .claude.json";
}

/* =============================================================================================
   Uma janela
   ============================================================================================= */

/**
 * Selo de frescor de UMA janela: "ao vivo" só com medição recente; senão, a idade.
 *
 * `idadeCartao` é a idade que o cabeçalho do cartão já mostra. Quando a janela tem essa mesma
 * idade, o selo dela só repetiria o cabeçalho ("medido há 2 h" em cima, "há 2 h" em cada janela),
 * então não aparece. Ele aparece quando acrescenta: a 5h ao vivo agora e a semanal ainda com a
 * leitura de 2 h atrás.
 */
function SeloFrescor({ w, e, idadeCartao }: { w: WindowView; e: EstadoJanela; idadeCartao: number | null }) {
  const dica = `Medido ${fmt.when(w.measured_ms)} · ${sourceText(w)}`;
  const repete = idadeCartao != null && Math.abs(e.idadeMin - idadeCartao) < 1 && !(e.fresca && w.source === "live");
  if (repete) return null;
  if (e.fresca && w.source === "live") {
    return (
      <Tooltip content={dica}>
        <Badge tone="ok" icon={Radio}>
          ao vivo
        </Badge>
      </Tooltip>
    );
  }
  return (
    <Tooltip content={dica}>
      <Badge tone={e.fresca ? "neutral" : "warn"} icon={Clock}>
        {e.fresca ? "agora" : fmt.ageMin(e.idadeMin)}
      </Badge>
    </Tooltip>
  );
}

function WindowRow({ w, e, idadeCartao }: { w: WindowView; e: EstadoJanela; idadeCartao: number | null }) {
  const sev = w.severity ?? "";

  if (e.expirada) {
    // Janela que acabou: nada de número nem barra cheia, porque o número é de uma janela que
    // não existe mais. Trilha vazia e neutra, e a frase do que aconteceu.
    return (
      <div className="flex min-w-0 flex-col gap-1">
        <div className="flex items-baseline justify-between gap-2">
          <span className="ellipsis text-sm text-fg-2">{w.label}</span>
          <span className="flex shrink-0 items-center gap-1.5">
            <SeloFrescor w={w} e={e} idadeCartao={idadeCartao} />
            <span className="tabular text-sm font-semibold text-muted">—</span>
          </span>
        </div>
        <div className="h-1.5 w-full rounded-full border border-dashed border-line-strong" aria-label={`${w.label}: janela reiniciada, sem medição`} />
        <div className="flex items-start gap-1 text-xs text-fg-2">
          <RotateCcw size={11} className="mt-0.5 shrink-0" />
          <span className="min-w-0">{e.veredito}</span>
        </div>
        <span className="text-xs text-muted">{e.detalhe}</span>
      </div>
    );
  }

  const Icone = ICONE[e.tom];
  return (
    <div className="flex min-w-0 flex-col gap-1">
      <div className="flex items-baseline justify-between gap-2">
        <span className={cn("ellipsis text-sm", sev === "critical" ? "text-danger-text" : sev === "warning" ? "text-warn-text" : "text-fg-2")}>
          {w.label}
        </span>
        <span className="flex shrink-0 items-center gap-1.5">
          <SeloFrescor w={w} e={e} idadeCartao={idadeCartao} />
          <span className="tabular text-sm font-semibold" style={{ color: w.percent >= 75 ? levelColor(w.percent) : undefined }}>
            {fmt.pctOf(w.percent)}
          </span>
        </span>
      </div>

      <Meter percent={w.percent} className="w-full" label={`${w.label}: ${fmt.pctOf(w.percent)} usados`} />

      {/* Veredito primeiro, em frase; o ritmo vem depois, como detalhe. */}
      <div className={cn("flex items-start gap-1 text-xs", COR[e.tom], e.tom === "danger" && "font-medium")}>
        <Icone size={11} strokeWidth={2.5} className="mt-0.5 shrink-0" />
        <span className="min-w-0">{e.veredito}</span>
      </div>
      <div className="flex flex-wrap items-center gap-x-2 text-xs text-muted">
        <span>{resetIn(w.resets_at)}</span>
        {quandoReset(w) && <span>({quandoReset(w)})</span>}
        {e.detalhe && <span>· {e.detalhe}</span>}
      </div>
    </div>
  );
}

/* =============================================================================================
   Um cartão de conta
   ============================================================================================= */

/**
 * Conta sem medição nenhuma: cartão COMPACTO, com o que fazer.
 *
 * O texto antigo ("aparecem depois do primeiro uso do CLI") era falso para a conta Trabalho, que tem
 * 71 conversas de uso: o CLI em modo headless não grava o cache de limites, e quando grava pode
 * apagar. Quem mede, de forma confiável, é o Tandem — no `rate_limit_event` de cada resposta de
 * uma conversa que roda pelo app.
 */
function LimitCardVazio({ l, index }: { l: AccountLimits; index: number }) {
  return (
    <GlassCard
      level={2}
      accent={l.color}
      className="flex min-w-0 flex-col gap-1.5 px-4 py-3"
      initial={{ opacity: 0, y: 12 }}
      animate={{ opacity: 1, y: 0 }}
      transition={{ duration: 0.3, delay: staggerCards(index) }}
      style={{ "--acc": l.color } as CSSProperties}
    >
      <div className="flex items-center gap-2">
        <Dot color={l.color} />
        <strong className="ellipsis font-semibold">{l.name}</strong>
        <Badge tone="neutral">sem medição</Badge>
      </div>
      <p className="text-sm text-muted">
        {l.other_identity
          ? "O cache de limites que existe é de outra conta, então não vale para esta. "
          : "Ainda não houve uma medição dos limites desta conta. "}
        O Tandem mede a cada resposta de uma conversa desta conta aberta pelo app.
      </p>
    </GlassCard>
  );
}

function LimitCard({ l, index }: { l: AccountLimits; index: number }) {
  const agora = useMetrics((s) => s.now);
  const janelas = [...l.windows].sort((a, b) => kindOrder(a.kind) - kindOrder(b.kind));
  const estados = janelas.map((w) => estadoJanela(w, agora));

  // Manchete do cartão: o veredito da janela que mais exige ação. Se nenhuma exige, a frase diz
  // que está tudo dentro, e qual é a janela mais apertada — que é o que sobra perguntar.
  let topo = 0;
  estados.forEach((e, i) => {
    const t = estados[topo]!;
    if (PESO[e.tom] > PESO[t.tom] || (PESO[e.tom] === PESO[t.tom] && (e.restante ?? 101) < (t.restante ?? 101))) topo = i;
  });
  const eTopo = estados[topo];
  const wTopo = janelas[topo];
  const IconeTopo = eTopo ? ICONE[eTopo.tom] : CircleCheck;
  const manchete =
    !eTopo || !wTopo
      ? ""
      : eTopo.tom === "danger" || eTopo.tom === "warn"
        ? `${wTopo.short === "5h" ? "Sessão de 5h" : wTopo.label}: ${eTopo.veredito.charAt(0).toLowerCase()}${eTopo.veredito.slice(1)}`
        : estados.every((e) => e.expirada)
          ? "Todas as janelas reiniciaram desde a última medição"
          : `Dentro do limite · o mais apertado é ${wTopo.short === "5h" ? "a sessão de 5h" : `a ${wTopo.short}`}, com ${fmt.pctOf(eTopo.restante ?? 0)} livres`;

  return (
    <GlassCard
      level={2}
      accent={l.color}
      className="flex min-w-0 flex-col pb-3.5"
      initial={{ opacity: 0, y: 12 }}
      animate={{ opacity: 1, y: 0 }}
      transition={{ duration: 0.3, delay: staggerCards(index) }}
      style={{ "--acc": l.color } as CSSProperties}
    >
      {/* Cabeçalho: conta à esquerda, idade da medição mais nova à direita. */}
      <div className="flex items-center gap-2 px-4 pt-3.5">
        <Dot color={l.color} />
        <h3 className="ellipsis text-lg font-semibold text-fg">{l.name}</h3>
        <span className="flex-1" />
        <Tooltip
          content={
            l.stale
              ? `Última medição ${fmt.ageMin(l.age_min)}. O número pode ter mudado desde então: uma conversa nesta conta pelo Tandem mede de novo.`
              : `Medido ${fmt.ageMin(l.age_min)}.`
          }
        >
          <span className={cn("inline-flex items-center gap-1 text-xs", l.stale ? "text-warn-text" : "text-muted")}>
            <Clock size={11} />
            medido {fmt.ageMin(l.age_min)}
          </span>
        </Tooltip>
      </div>

      {/* A manchete: a resposta da pergunta, antes de qualquer barra. */}
      {manchete && eTopo && (
        <div
          className={cn(
            "mx-4 mt-2.5 mb-3 flex items-start gap-2 rounded-md border px-3 py-2 text-sm font-medium",
            eTopo.tom === "danger"
              ? "border-danger-text/35 bg-danger-soft text-danger-text"
              : eTopo.tom === "warn"
                ? "border-warn-text/35 bg-warn-soft text-warn-text"
                : eTopo.tom === "ok"
                  ? "border-ok-text/30 bg-ok-soft text-ok-text"
                  : "border-line bg-surface-2 text-fg-2",
          )}
        >
          <IconeTopo size={15} className="mt-0.5 shrink-0" />
          <span className="min-w-0">{manchete}</span>
        </div>
      )}

      <div className="flex min-w-0 flex-col gap-3 px-4">
        {
          <>
            {/* Duas colunas a partir de 240 px por janela: rótulos como "Semanal (todos os
                modelos)" não cabem numa coluna estreita. */}
            <div className="grid min-w-0 gap-x-4 gap-y-3 [grid-template-columns:repeat(auto-fill,minmax(240px,1fr))]">
              {janelas.map((w, i) => (
                <WindowRow key={w.kind} w={w} e={estados[i]!} idadeCartao={l.age_min} />
              ))}
            </div>

            {l.extra && (
              <div className="flex flex-col gap-1 border-t border-line pt-2.5">
                <div className="flex items-baseline justify-between gap-2 text-sm">
                  <span className="inline-flex items-center gap-1.5 text-fg-2">
                    <Wallet size={13} />
                    Créditos extras
                  </span>
                  <span className="tabular font-semibold">{fmt.pctOf(l.extra.percent)}</span>
                </div>
                <Meter percent={l.extra.percent} label="Créditos extras" className="w-full" />
                <span className="text-xs text-muted">
                  {fmt.money(l.extra.used, l.extra.currency)} de {fmt.money(l.extra.limit, l.extra.currency)} ·{" "}
                  {l.extra.enabled
                    ? "ativado"
                    : l.extra.disabled_reason === "out_of_credits"
                      ? "desativado (sem créditos)"
                      : l.extra.disabled_reason
                        ? `desativado (${l.extra.disabled_reason})`
                        : "desativado"}
                </span>
              </div>
            )}

            {l.breakdown.length > 0 && (
              <div className="flex flex-wrap items-center gap-1.5 border-t border-line pt-2.5">
                <span className="text-xs text-muted">Semana por superfície:</span>
                {l.breakdown.map(([nome, p]) => (
                  <Badge key={nome} tone="neutral">
                    {nome} {fmt.pctOf(p)}
                  </Badge>
                ))}
              </div>
            )}
          </>
        }
      </div>
    </GlassCard>
  );
}

/* =============================================================================================
   Grade
   ============================================================================================= */

/** Um cartão por conta, na ordem da configuração. */
export function LimitCards() {
  const limits = useMetrics((s) => s.limits);
  const loaded = useMetrics((s) => s.loaded);

  if (!loaded) {
    return (
      <div className="grid gap-4 [grid-template-columns:repeat(auto-fill,minmax(340px,1fr))]">
        <GlassCard level={2} className="p-4">
          <SkeletonRows rows={4} />
        </GlassCard>
        <GlassCard level={2} className="p-4">
          <SkeletonRows rows={4} />
        </GlassCard>
      </div>
    );
  }

  if (!limits.length) {
    return (
      <p className="flex items-center gap-2 text-sm text-muted">
        <CircleAlert size={14} />
        Nenhuma conta configurada ainda.
      </p>
    );
  }

  // Contas medidas primeiro (cartão cheio), as sem medição depois (cartão compacto). Uma grade
  // só, com `items-start`: o compacto senta ao lado do cheio, na altura dele. Antes o cartão vazio
  // tinha a altura do cheio, com uma frase só dentro.
  const ordem = [...limits.filter((l) => l.has_data), ...limits.filter((l) => !l.has_data)];
  return (
    <div className="grid min-w-0 items-start gap-4 [grid-template-columns:repeat(auto-fill,minmax(340px,1fr))]">
      {ordem.map((l, i) => (l.has_data ? <LimitCard key={l.account} l={l} index={i} /> : <LimitCardVazio key={l.account} l={l} index={i} />))}
    </div>
  );
}

/* =============================================================================================
   Resumo dos blocos de 5h ativos (fica no cartão do gráfico de blocos)
   ============================================================================================= */

/** Linha "bloco ativo agora" por conta, com ritmo e projeção. */
export function ActiveBlocks({
  blocks,
  colorOf,
  nameOf,
}: {
  blocks: { account: string; start: number; end: number; burn_per_min: number; projected_total: number | null; active: boolean; anchored: boolean; novos: number }[];
  colorOf: (a: string) => string;
  nameOf: (a: string) => string;
}) {
  const ativos = blocks.filter((b) => b.active);
  if (!ativos.length) return <p className="text-sm text-muted">Nenhum bloco de 5h ativo agora.</p>;
  return (
    <div className="flex flex-col gap-1.5">
      {ativos.map((b) => (
        <motion.div
          key={`${b.account}-${b.start}`}
          initial={{ opacity: 0, x: -6 }}
          animate={{ opacity: 1, x: 0 }}
          className="flex flex-wrap items-center gap-2 text-sm"
        >
          <Dot color={colorOf(b.account)} />
          <strong className="font-semibold">{nameOf(b.account)}</strong>
          <span className="text-fg-2">
            {fmt.time(b.start)}–{fmt.time(b.end)}
          </span>
          <Badge tone="acc">{fmt.compact(b.novos)} novos</Badge>
          <Badge tone="neutral" icon={Activity}>
            {fmt.compact(b.burn_per_min)}/min
          </Badge>
          {b.projected_total != null && <Badge tone="info">projeção {fmt.compact(b.projected_total)}</Badge>}
          {!b.anchored && (
            <Tooltip content="A janela deste bloco foi reconstruída pelos horários dos eventos: o começo e o fim são aproximados.">
              <Badge tone="warn" icon={FlaskConical}>
                janela estimada
              </Badge>
            </Tooltip>
          )}
        </motion.div>
      ))}
    </div>
  );
}
