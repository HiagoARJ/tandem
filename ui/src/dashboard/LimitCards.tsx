/**
 * Cartões de limite por conta (topo do painel) e os textos de projeção que a barra de status
 * também usa.
 *
 * Porte de `ui-leptos/src/dashboard/limits.rs`: 5h, semanais (todos os modelos, Opus, Sonnet,
 * apps, Cowork), ritmo em %/h, previsão de 100%, aviso de estouro antes do reset, créditos
 * extras, divisão da semana por superfície e idade do dado.
 *
 * ===== O QUE É NOVO NESTA LEVA =====
 * Cada janela diz **de onde veio o número**: `source = "live"` é um `rate_limit_event` que
 * chegou de uma conversa aberta agora; `source = "cache"` é o `cachedUsageUtilization` que o CLI
 * gravou no `.claude.json` (pode estar velho). Isso vira um selo por janela, e não só um selo
 * por cartão, porque é normal a janela de 5h estar ao vivo e a semanal ainda vir do cache.
 */

import { motion } from "motion/react";
import { Activity, CircleAlert, Clock, Radio, TriangleAlert, Wallet } from "lucide-react";
import type { CSSProperties } from "react";
import { cn } from "../lib/cn";
import { levelColor, resetIn } from "../lib/format";
import { staggerCards } from "../lib/motion";
import { Badge, Dot } from "../components/Badge";
import { CardHeader, GlassCard, SkeletonRows } from "../components/Glass";
import { Meter } from "../components/Meter";
import { Tooltip } from "../components/Tooltip";
import * as fmt from "./fmt";
import { useMetrics } from "./store";
import { kindOrder, type AccountLimits, type WindowView } from "./types";

/* =============================================================================================
   Textos de projeção (compartilhados com a barra de status)
   ============================================================================================= */

export interface ProjTexto {
  /** Frase pronta, ou vazia quando não há projeção nenhuma. */
  texto: string;
  /** É um aviso de que vai estourar antes do reset? */
  aviso: boolean;
  /** Ritmo em %/h que foi usado (para mostrar solto em algum canto). */
  rate: number | null;
}

/**
 * Frase da projeção de uma janela.
 *
 * As quatro saídas possíveis, na ordem em que são decididas:
 * 1. a janela já reiniciou depois da leitura — o % na tela é de uma janela que não existe mais;
 * 2. não há ritmo (só uma medição nesta janela) — não dá para projetar;
 * 3. o ritmo levaria a 100% **antes** do reset — é o aviso que interessa;
 * 4. chega a 100% depois do reset (ou seja, não estoura).
 */
export function projectionText(w: WindowView, agora: number): ProjTexto {
  const p = w.projection;
  if (!p) return { texto: "", aviso: false, rate: null };
  if (p.expired) {
    return { texto: "A janela já reiniciou desde a leitura; abra uma conversa nesta conta para atualizar.", aviso: false, rate: null };
  }
  const rate = p.recent_rate ?? p.avg_rate;
  if (rate == null) return { texto: "Ritmo ainda indefinido (só uma medição nesta janela).", aviso: false, rate: null };
  const tipo = p.recent_rate != null ? "recente" : "média da janela";
  const base = `Ritmo ${fmt.dec(rate, 1)}%/h (${tipo})`;
  if (rate <= 0) return { texto: `${base} · sem consumo desde a última leitura`, aviso: false, rate };
  const eta = p.hits_100_at ? Date.parse(p.hits_100_at) : NaN;
  if (Number.isNaN(eta)) return { texto: base, aviso: false, rate };
  if (eta < agora) return { texto: `${base} na leitura; o dado está velho — abra uma conversa para atualizar`, aviso: false, rate };
  if (p.hits_before_reset) return { texto: `${base} · 100% ${fmt.when(eta)} · vai estourar antes do reset`, aviso: true, rate };
  return { texto: `${base} · 100% ${fmt.when(eta)} (depois do reset)`, aviso: false, rate };
}

/** Explicação da origem do número de uma janela. */
export function sourceText(w: WindowView): string {
  return w.source === "live"
    ? "ao vivo: veio de um rate_limit_event de uma conversa aberta agora"
    : "cache do CLI: o valor que o Claude Code gravou no .claude.json";
}

/* =============================================================================================
   Uma janela
   ============================================================================================= */

function WindowRow({ w }: { w: WindowView }) {
  // `now` é o relógio do hub (30 s): sem ele a contagem para o reset congelaria na tela.
  const agora = useMetrics((s) => s.now);
  const { texto, aviso } = projectionText(w, agora);
  const sev = w.severity ?? "";
  const resetMs = w.resets_at ? Date.parse(w.resets_at) : NaN;

  return (
    <div className="flex min-w-0 flex-col gap-1">
      <div className="flex items-baseline justify-between gap-2">
        <span
          className={cn(
            "ellipsis text-sm",
            sev === "critical" ? "text-danger-text" : sev === "warning" ? "text-warn-text" : "text-fg-2",
          )}
        >
          {w.label}
        </span>
        <span className="flex shrink-0 items-center gap-1.5">
          {/* Selo da origem POR JANELA: a de 5h pode estar ao vivo e a semanal, não. */}
          <Tooltip content={sourceText(w)}>
            {w.source === "live" ? (
              <Badge tone="ok" icon={Radio}>
                ao vivo
              </Badge>
            ) : (
              <Badge tone="neutral">cache</Badge>
            )}
          </Tooltip>
          <span className="tabular text-sm font-semibold" style={{ color: w.percent >= 75 ? levelColor(w.percent) : undefined }}>
            {fmt.pctOf(w.percent)}
          </span>
        </span>
      </div>

      <Meter percent={w.percent} className="w-full" />

      <div className="flex flex-wrap items-center gap-x-2 text-xs text-muted">
        <span>{resetIn(w.resets_at)}</span>
        {!Number.isNaN(resetMs) && <span>({fmt.when(resetMs)})</span>}
        <Tooltip content={`Medido ${fmt.when(w.measured_ms)} · ${sourceText(w)}`}>
          <span className="inline-flex items-center gap-1">
            <Clock size={10} />
            {fmt.when(w.measured_ms)}
          </span>
        </Tooltip>
      </div>

      {texto && (
        <div className={cn("flex items-start gap-1 text-xs", aviso ? "font-medium text-danger-text" : "text-fg-2")}>
          {aviso && <TriangleAlert size={11} strokeWidth={2.5} className="mt-0.5 shrink-0" />}
          <span className="min-w-0">{texto}</span>
        </div>
      )}
    </div>
  );
}

/* =============================================================================================
   Um cartão de conta
   ============================================================================================= */

function LimitCard({ l, index }: { l: AccountLimits; index: number }) {
  const algumAoVivo = l.windows.some((w) => w.source === "live");
  const janelas = [...l.windows].sort((a, b) => kindOrder(a.kind) - kindOrder(b.kind));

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
      <CardHeader
        title={
          <span className="flex items-center gap-2">
            <Dot color={l.color} />
            <span className="ellipsis">{l.name}</span>
          </span>
        }
        subtitle={
          <span className="flex flex-wrap items-center gap-1.5">
            {algumAoVivo && (
              <Tooltip content="Alguma janela veio de um rate_limit_event de uma conversa aberta agora.">
                <Badge tone="ok" icon={Radio}>
                  ao vivo
                </Badge>
              </Tooltip>
            )}
            {l.stale && l.has_data && (
              <Tooltip content="Mais de 5 minutos desde a última medição. Abra uma conversa nesta conta para o CLI atualizar o cache.">
                <Badge tone="warn" icon={TriangleAlert}>
                  desatualizado
                </Badge>
              </Tooltip>
            )}
            <span>{l.age_min == null ? "sem medição" : `atualizado ${fmt.ageMin(l.age_min)}`}</span>
          </span>
        }
      />

      <div className="flex min-w-0 flex-col gap-3 px-4">
        {!l.has_data ? (
          <p className="text-sm text-muted">
            {l.other_identity
              ? "O cache de limites é de outra conta. Abra uma conversa nesta conta para atualizar."
              : "Sem dados de limite ainda. Eles aparecem depois do primeiro uso do CLI nesta conta."}
          </p>
        ) : (
          <>
            {/* Duas colunas a partir de 260 px por janela: rótulos como "Semanal (todos os
                modelos)" não cabem numa coluna estreita. */}
            <div className="grid min-w-0 gap-x-4 gap-y-3 [grid-template-columns:repeat(auto-fill,minmax(240px,1fr))]">
              {janelas.map((w) => (
                <WindowRow key={w.kind} w={w} />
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
        )}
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

  return (
    <div className="grid min-w-0 gap-4 [grid-template-columns:repeat(auto-fill,minmax(340px,1fr))]">
      {limits.map((l, i) => (
        <LimitCard key={l.account} l={l} index={i} />
      ))}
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
              <Badge tone="warn" icon={TriangleAlert}>
                janela estimada
              </Badge>
            </Tooltip>
          )}
        </motion.div>
      ))}
    </div>
  );
}
