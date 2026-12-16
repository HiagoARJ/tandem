/**
 * KPIs, médias e picos, qualidade da atribuição, custo com origem e quem realmente rodou.
 *
 * ===== A MUDANÇA MAIS IMPORTANTE DO PAINEL =====
 *
 * O número herói **não é mais o total de tokens**. É `Report.total.new_tokens` — tokens novos,
 * ou seja, entrada + saída + escrita de cache. `Report.primary_metric` confirma isso vindo do
 * backend como `"new_tokens"`, e todos os rankings e médias já usam essa métrica.
 *
 * Por quê, em um número: nos 7 dias de uso real do usuário, deram **39,8 M de tokens novos
 * contra 1,54 B de leitura de cache**. O "total" antigo era 39x maior e não dizia nada sobre o
 * que pesa no plano — era basicamente um contador de releitura de contexto. A leitura de cache
 * continua na tela (é informação de contexto e de eficiência), mas em segundo plano: cartão
 * menor, sem destaque, e com a razão explicada na dica.
 *
 * Os outros três blocos daqui existem porque agora **o número vem com procedência**:
 * - [`AttributionPanel`] — quanto do número é declarado pela transcrição e quanto é palpite pela
 *   pasta (`Report.attribution`);
 * - [`CostPanel`] — custo oficial do CLI contra estimado pela tabela de preços (`Report.cost`);
 * - [`IdentityPanel`] — qual identidade do Claude realmente rodou (`Report.by_identity`).
 */

import { AnimatePresence, motion } from "motion/react";
import {
  BadgeDollarSign,
  Boxes,
  ChevronDown,
  ChevronUp,
  CircleHelp,
  Database,
  DatabaseZap,
  FlaskConical,
  Gauge,
  Globe,
  IdCard,
  MessageSquare,
  Repeat,
  Sparkles,
  TriangleAlert,
  Users,
  type LucideIcon,
} from "lucide-react";
import { useState, type ReactNode } from "react";
import { cn } from "../lib/cn";
import { collapseVariants, staggerCards } from "../lib/motion";
import { Badge } from "../components/Badge";
import { Button } from "../components/Button";
import { CardHeader, GlassCard, Notice } from "../components/Glass";
import { AnimatedNumber, Meter } from "../components/Meter";
import { Tooltip } from "../components/Tooltip";
import { RankBar } from "./charts";
import * as fmt from "./fmt";
import {
  cacheWrite,
  catColor,
  costSourceLabel,
  sumNew,
  sumProcessed,
  viaLabel,
  type Report,
  type SessionInfo,
} from "./types";

/* =============================================================================================
   Cartão de KPI
   ============================================================================================= */

function Kpi({
  label,
  value,
  sub,
  tip,
  cat,
  icon: Icon,
  index = 0,
  className,
}: {
  label: ReactNode;
  value: number;
  /** Como escrever o número (padrão: compacto k/M/B). */
  sub?: ReactNode;
  tip?: ReactNode;
  /** Índice da paleta categórica, quando o KPI corresponde a uma camada do gráfico. */
  cat?: number;
  icon?: LucideIcon;
  index?: number;
  className?: string;
}) {
  const corpo = (
    <GlassCard
      level={2}
      className={cn("flex min-w-0 flex-col gap-0.5 px-3 py-2.5", className)}
      initial={{ opacity: 0, y: 10 }}
      animate={{ opacity: 1, y: 0 }}
      transition={{ duration: 0.28, delay: staggerCards(index) }}
    >
      <div className="flex items-center gap-1.5 text-xs text-muted">
        {cat != null && <span className="h-2.5 w-2.5 shrink-0 rounded-[3px]" style={{ background: catColor(cat) }} aria-hidden />}
        {Icon && <Icon size={12} className="shrink-0" />}
        <span className="ellipsis">{label}</span>
      </div>
      {/* O número CONTA até o valor; `tabular` evita o texto pular de largura a cada quadro. */}
      <AnimatedNumber value={value} format={(n) => fmt.compact(n)} className="text-xl font-semibold text-fg" />
      {sub && <div className="text-2xs text-muted">{sub}</div>}
    </GlassCard>
  );
  return tip ? (
    <Tooltip content={tip} className="block min-w-0">
      {corpo}
    </Tooltip>
  ) : (
    corpo
  );
}

/** Um KPI cujo valor é texto pronto (razão, dois números, moeda). */
function KpiText({
  label,
  value,
  sub,
  tip,
  icon: Icon,
  index = 0,
}: {
  label: ReactNode;
  value: ReactNode;
  sub?: ReactNode;
  tip?: ReactNode;
  icon?: LucideIcon;
  index?: number;
}) {
  const corpo = (
    <GlassCard
      level={2}
      className="flex min-w-0 flex-col gap-0.5 px-3 py-2.5"
      initial={{ opacity: 0, y: 10 }}
      animate={{ opacity: 1, y: 0 }}
      transition={{ duration: 0.28, delay: staggerCards(index) }}
    >
      <div className="flex items-center gap-1.5 text-xs text-muted">
        {Icon && <Icon size={12} className="shrink-0" />}
        <span className="ellipsis">{label}</span>
      </div>
      <div className="tabular ellipsis text-xl font-semibold text-fg">{value}</div>
      {sub && <div className="text-2xs text-muted">{sub}</div>}
    </GlassCard>
  );
  return tip ? (
    <Tooltip content={tip} className="block min-w-0">
      {corpo}
    </Tooltip>
  ) : (
    corpo
  );
}

/* =============================================================================================
   Herói: tokens novos
   ============================================================================================= */

/**
 * Cartão grande do número principal, com a composição por camada e a leitura de cache como
 * comparação explícita.
 */
function HeroNewTokens({ r }: { r: Report }) {
  const t = r.total.tokens;
  const novos = sumNew(r.total);
  const proc = sumProcessed(r.total);
  // Quantas vezes o processado é maior que o que pesa. É o número que explica a mudança.
  const fator = novos > 0 ? proc / novos : 0;
  const partes = [
    { label: "Entrada", v: t.input, cat: 1 },
    { label: "Saída", v: Math.max(0, t.output - t.thinking), cat: 2 },
    { label: "Thinking", v: Math.min(t.thinking, t.output), cat: 3 },
    { label: "Escrita de cache", v: cacheWrite(t), cat: 4 },
  ];

  return (
    <GlassCard
      level={3}
      className="flex min-w-0 flex-col gap-2.5 p-4 md:col-span-2"
      initial={{ opacity: 0, y: 10 }}
      animate={{ opacity: 1, y: 0 }}
      transition={{ duration: 0.3 }}
    >
      <div className="flex items-start justify-between gap-3">
        <div className="min-w-0">
          <div className="flex items-center gap-1.5 text-xs text-muted">
            <Sparkles size={12} />
            Tokens novos
            <Tooltip content="Entrada + saída + escrita de cache. É o que de fato pesa no plano: leitura de cache não entra. É a métrica principal de todo o painel (Report.primary_metric).">
              <CircleHelp size={11} className="cursor-help text-muted" />
            </Tooltip>
          </div>
          <AnimatedNumber value={novos} format={(n) => fmt.compact(n)} className="text-3xl font-bold text-fg" />
          <div className="text-xs text-muted">
            <span className="tabular">{fmt.int(novos)}</span> tokens
          </div>
        </div>
        {r.primary_metric === "new_tokens" && (
          <Tooltip content="O backend confirma que os rankings, as médias e os picos deste relatório usam tokens novos.">
            <Badge tone="accent">métrica principal</Badge>
          </Tooltip>
        )}
      </div>

      {/* Composição: uma barra só, segmentada pelas camadas que são token novo. */}
      <div className="flex h-2 w-full overflow-hidden rounded-full bg-track" aria-hidden>
        {partes.map((p) => (
          <motion.div
            key={p.label}
            style={{ background: catColor(p.cat) }}
            initial={{ width: 0 }}
            animate={{ width: novos > 0 ? `${(p.v / novos) * 100}%` : "0%" }}
            transition={{ duration: 0.6 }}
          />
        ))}
      </div>
      <div className="flex flex-wrap gap-x-3 gap-y-0.5 text-2xs text-muted">
        {partes.map((p) => (
          <span key={p.label} className="inline-flex items-center gap-1">
            <span className="h-2 w-2 shrink-0 rounded-[2px]" style={{ background: catColor(p.cat) }} aria-hidden />
            {p.label} <span className="tabular text-fg-2">{fmt.compact(p.v)}</span>
          </span>
        ))}
      </div>

      {/* A leitura de cache, dita como comparação e não como total. */}
      <div className="flex flex-wrap items-baseline gap-x-2 gap-y-0.5 border-t border-line pt-2 text-xs">
        <span className="text-muted">Leitura de cache:</span>
        <span className="tabular font-medium text-fg-2">{fmt.compact(t.cache_read)}</span>
        {fator > 1.5 && (
          <Tooltip content="Leitura de cache é contexto relido — barato e já pago. Somada ao resto ela dominaria o número e esconderia o que pesa; por isso o destaque são os tokens novos, e este é só o fator de comparação.">
            <span className="cursor-help text-muted">
              (o processado é <span className="tabular text-fg-2">{fmt.dec(fator, 1)}x</span> o que pesa)
            </span>
          </Tooltip>
        )}
      </div>
    </GlassCard>
  );
}

/* =============================================================================================
   Grade de KPIs
   ============================================================================================= */

/**
 * Os números do período.
 *
 * **Quatro em destaque, o resto recolhido.** A versão anterior tinha 12 cartões do mesmo peso —
 * entrada, saída, thinking, escrita 5m, escrita 1h, leitura de cache, processado, buscas… — e o
 * olho não tinha por onde começar (a auditoria achou "Buscas / fetches web 0 / 0" sozinho numa
 * linha). O cartão herói de tokens novos já mostra a composição por tipo, então os cartões por
 * tipo eram, em grande parte, repetição: foram para "Detalhe por tipo de token", fechado.
 */
export function Kpis({ r }: { r: Report }) {
  const [detalhe, setDetalhe] = useState(false);
  return (
    <div className="flex min-w-0 flex-col gap-2.5">
      {/* `items-start`: sem ele os três cartões pequenos esticavam até a altura do herói e viravam
          caixas altas e vazias ao lado dele. */}
      <div className="grid min-w-0 items-start gap-2.5 [grid-template-columns:repeat(auto-fill,minmax(158px,1fr))]">
        <HeroNewTokens r={r} />
        <Kpi label="Requisições" value={r.total.requests} icon={Repeat} tip={`${fmt.int(r.total.requests)} chamadas à API`} index={1} />
        <Kpi label="Conversas" value={r.sessions} icon={MessageSquare} index={2} />
        <KpiText
          label="Acerto de cache"
          value={fmt.ratio(r.cache_hit_ratio)}
          icon={Gauge}
          tip="leitura de cache ÷ (entrada + leitura de cache + escrita de cache)"
          index={3}
        />
      </div>

      <Button
        size="xs"
        variant="subtle"
        icon={detalhe ? ChevronUp : ChevronDown}
        aria-expanded={detalhe}
        onClick={() => setDetalhe((v) => !v)}
        className="self-start"
      >
        {detalhe ? "Esconder o detalhe por tipo de token" : "Detalhe por tipo de token"}
      </Button>

      <AnimatePresence initial={false}>
        {detalhe && (
          <motion.div
            variants={collapseVariants}
            initial="initial"
            animate="animate"
            exit="exit"
            transition={{ duration: 0.22 }}
            className="overflow-hidden"
          >
            <KpisDetalhe r={r} />
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}

/** Os cartões por tipo de token (antes ficavam todos à vista, com o mesmo peso do principal). */
function KpisDetalhe({ r }: { r: Report }) {
  const t = r.total.tokens;
  const exato = (v: number) => `${fmt.int(v)} tokens`;
  return (
    <div className="grid min-w-0 gap-2.5 [grid-template-columns:repeat(auto-fill,minmax(158px,1fr))]">
      <Kpi label="Entrada" value={t.input} cat={1} tip={exato(t.input)} index={1} />
      <Kpi label="Saída" value={t.output} cat={2} tip={`${exato(t.output)} (inclui o thinking)`} index={2} />
      <Kpi label="Thinking" value={t.thinking} cat={3} tip={`${exato(t.thinking)} · é uma parte da saída, não soma por fora`} index={3} />
      <Kpi label="Cache write 5m" value={t.cache_write_5m} cat={4} tip={exato(t.cache_write_5m)} index={4} />
      <Kpi label="Cache write 1h" value={t.cache_write_1h} cat={5} tip={exato(t.cache_write_1h)} index={5} />
      <Kpi
        label="Leitura de cache"
        value={t.cache_read}
        cat={6}
        icon={Database}
        sub="não é token novo"
        tip={`${exato(t.cache_read)}\nContexto relido do cache: não pesa no plano. Está aqui por informação, não como total.`}
        index={6}
      />
      <Kpi
        label="Processado (com cache)"
        value={sumProcessed(r.total)}
        icon={DatabaseZap}
        sub="tudo que a API viu"
        tip="Tokens novos + leitura de cache. É o número grande e pouco informativo: serve para comparar volume, não para medir consumo de plano."
        index={7}
      />
      <KpiText
        label="Buscas / fetches web"
        value={`${fmt.int(r.web_search)} / ${fmt.int(r.web_fetch)}`}
        icon={Globe}
        tip="Chamadas de WebSearch e de WebFetch no período."
        index={8}
      />
    </div>
  );
}

/* =============================================================================================
   Médias e picos
   ============================================================================================= */

export function AveragesPanel({
  r,
  onSession,
}: {
  r: Report;
  onSession: (id: string) => void;
}) {
  const a = r.averages;
  const itens: { label: string; v: number; tip: string }[] = [
    { label: "Por hora ativa", v: a.per_active_hour, tip: "Tokens novos ÷ horas com algum uso" },
    { label: "Por hora corrida", v: a.per_elapsed_hour, tip: "Tokens novos ÷ horas do período" },
    { label: "Por dia ativo", v: a.per_active_day, tip: "Tokens novos ÷ dias com algum uso" },
    { label: "Por dia corrido", v: a.per_calendar_day, tip: "Tokens novos ÷ dias do período" },
    { label: "Por semana", v: a.per_week, tip: "Tokens novos ÷ semanas do período" },
    { label: "Por requisição", v: a.per_request, tip: "Tokens novos ÷ chamadas à API" },
    { label: "Por conversa", v: a.per_session, tip: "Tokens novos ÷ conversas" },
  ];
  const pico = r.peaks.session;
  const infoPico: SessionInfo | undefined = pico ? r.sessions_info[pico[0]] : undefined;

  return (
    <div className="grid min-w-0 gap-x-4 gap-y-2 [grid-template-columns:repeat(auto-fill,minmax(168px,1fr))]">
      {itens.map((i) => (
        <Tooltip key={i.label} content={`${i.tip}\n${fmt.int(i.v)} tokens novos`} className="flex min-w-0 flex-col">
          <span className="flex min-w-0 cursor-help flex-col">
            <span className="text-xs text-muted">{i.label}</span>
            <strong className="tabular font-semibold">{fmt.compact(i.v)}</strong>
          </span>
        </Tooltip>
      ))}
      <span className="flex min-w-0 flex-col">
        <span className="text-xs text-muted">Horas / dias ativos</span>
        <strong className="tabular font-semibold">{`${fmt.int(a.active_hours)} h / ${fmt.int(a.active_days)} d`}</strong>
      </span>
      {r.peaks.hour && (
        <span className="flex min-w-0 flex-col">
          <span className="text-xs text-muted">Hora de pico</span>
          <strong className="ellipsis font-semibold">{`${fmt.peakLabel(r.peaks.hour[0])} · ${fmt.compact(r.peaks.hour[1])}`}</strong>
        </span>
      )}
      {r.peaks.day && (
        <span className="flex min-w-0 flex-col">
          <span className="text-xs text-muted">Dia de pico</span>
          <strong className="ellipsis font-semibold">{`${fmt.peakLabel(r.peaks.day[0])} · ${fmt.compact(r.peaks.day[1])}`}</strong>
        </span>
      )}
      {pico && (
        <button
          type="button"
          onClick={() => onSession(pico[0])}
          title="Abrir a conversa numa aba"
          className="flex min-w-0 cursor-pointer flex-col text-left [grid-column:span_2] hover:[&>strong]:text-accent-text"
        >
          <span className="text-xs text-muted">Maior conversa</span>
          <strong className="ellipsis font-semibold transition-colors">{`${fmt.compact(pico[1])} · ${infoPico?.title ?? pico[0]}`}</strong>
        </button>
      )}
    </div>
  );
}

/* =============================================================================================
   Qualidade da atribuição (`Report.attribution`)
   ============================================================================================= */

/**
 * Quanto do número é fato e quanto é palpite.
 *
 * O índice guarda **o que a transcrição disse** (`own_acct`, `own_org`, `via`); a conta dona é
 * decidida na consulta. Quando a transcrição não diz de quem é (`via = folder`), o Tandem chuta
 * pela regra de pasta. Esse chute é uma estimativa, e a tela precisa falar isso em voz alta:
 * `declared_ratio < 1` significa que parte do número que está na tela pode estar na conta errada.
 *
 * `declaredOnly` liga o filtro que descarta o palpite (é o `declared_only` do `ReportFilter`), o
 * jeito de ver só o que é certo.
 */
export function AttributionPanel({
  r,
  declaredOnly,
  onDeclaredOnly,
}: {
  r: Report;
  declaredOnly: boolean;
  onDeclaredOnly: (v: boolean) => void;
}) {
  const a = r.attribution;
  // Sem uso nenhum, a fração é 0/0: antes isso virava "Todo o uso tem dono declarado — 100%",
  // um parabéns por nada. Sem requisição, o painel diz que não há o que atribuir.
  const semUso = a.declared_requests + a.guessed_requests === 0;
  const tudoDeclarado = !semUso && a.guessed_new_tokens === 0 && a.guessed_requests === 0;
  const total = a.declared_new_tokens + a.guessed_new_tokens;
  const pct = semUso ? 0 : a.declared_ratio * 100;

  return (
    <GlassCard level={2} className="flex min-w-0 flex-col" initial={{ opacity: 0, y: 10 }} animate={{ opacity: 1, y: 0 }}>
      <CardHeader
        icon={Boxes}
        title="De onde vem este número"
        subtitle="Quanto do relatório é o dono declarado na transcrição e quanto é palpite pela pasta"
        actions={
          <Button
            size="xs"
            variant={declaredOnly ? "accent" : "subtle"}
            onClick={() => onDeclaredOnly(!declaredOnly)}
            title="Descarta os eventos sem dono declarado (o palpite pela pasta)"
          >
            {declaredOnly ? "só declarado: ligado" : "ver só o declarado"}
          </Button>
        }
      />
      <div className="flex min-w-0 flex-col gap-2.5 px-4 pb-4">
        <div className="flex items-baseline justify-between gap-3 text-sm">
          <span className="text-fg-2">Tokens novos com dono declarado</span>
          <span className="tabular font-semibold" style={{ color: pct >= 99 ? "var(--ok-text)" : pct >= 80 ? "var(--warn-text)" : "var(--danger-text)" }}>
            {semUso ? "—" : fmt.ratio(a.declared_ratio)}
          </span>
        </div>
        {/* Cor fixa por semântica (não a faixa de uso): aqui 100% é BOM, e `levelColor` acenderia
            vermelho justamente no caso certo. */}
        <Meter
          percent={pct}
          color={pct >= 99 ? "var(--ok-text)" : pct >= 80 ? "var(--warn-text)" : "var(--danger-text)"}
          className="w-full"
          label="Fração declarada"
        />

        {semUso ? (
          <Notice tone="info">Sem uso neste recorte: não há o que atribuir.</Notice>
        ) : tudoDeclarado ? (
          <Notice tone="ok">Todo o uso deste período tem dono declarado na transcrição. Nenhum número aqui é palpite.</Notice>
        ) : (
          <Notice tone="warn">
            <span className="flex items-start gap-1.5">
              <TriangleAlert size={13} className="mt-0.5 shrink-0" />
              <span>
                <strong>Parte deste relatório é estimativa.</strong> {fmt.compact(a.guessed_new_tokens)} tokens novos e{" "}
                {fmt.int(a.guessed_requests)} requisições não diziam de quem eram, e foram atribuídos pela regra de pasta — podem estar na conta
                errada. Use “ver só o declarado” para conferir o número sem palpite.
              </span>
            </span>
          </Notice>
        )}

        <div className="grid gap-x-4 gap-y-1 text-xs [grid-template-columns:repeat(auto-fill,minmax(150px,1fr))]">
          <span className="flex flex-col">
            <span className="text-muted">Declarado</span>
            <span className="tabular text-fg-2">
              {fmt.compact(a.declared_new_tokens)} · {fmt.int(a.declared_requests)} req.
            </span>
          </span>
          <span className="flex flex-col">
            <span className="inline-flex items-center gap-1 text-muted">
              <FlaskConical size={11} className="shrink-0" aria-label="estimativa" />
              Palpite pela pasta
            </span>
            <span className="tabular text-fg-2">
              {fmt.compact(a.guessed_new_tokens)} · {fmt.int(a.guessed_requests)} req.
            </span>
          </span>
        </div>

        {a.by_via.length > 0 && (
          <div className="flex min-w-0 flex-col gap-1.5 border-t border-line pt-2.5">
            <span className="text-xs text-muted">Por forma de atribuição</span>
            {a.by_via.map(([via, s], i) => {
              const v = sumNew(s);
              return (
                <div key={via} className="flex min-w-0 flex-col">
                  <div className="flex items-baseline justify-between gap-2 text-xs">
                    <span className="ellipsis text-fg-2">{viaLabel(via)}</span>
                    <span className="tabular shrink-0 text-muted">
                      {fmt.compact(v)} · {fmt.int(s.requests)} req.
                    </span>
                  </div>
                  <RankBar
                    percent={total > 0 ? (v / total) * 100 : 0}
                    color={via === "folder" ? "var(--warn-text)" : "var(--ok-text)"}
                    delay={i * 0.06}
                  />
                </div>
              );
            })}
          </div>
        )}
      </div>
    </GlassCard>
  );
}

/* =============================================================================================
   Custo com origem (`Report.cost`)
   ============================================================================================= */

/**
 * Custo oficial × estimado.
 *
 * Conversa inteiramente dentro do intervalo usa o `cost-state` que o **próprio CLI** gravou; o
 * resto é estimado pela tabela de preços (`pricing.toml`). `source` diz em qual dos três casos
 * estamos, e a tela mostra a divisão — custo "oficial" e custo "chutado" não são a mesma coisa e
 * não devem aparecer como um número só sem etiqueta.
 */
export function CostPanel({ r }: { r: Report }) {
  const c = r.cost;
  const tom = c.source === "official" ? "ok" : c.source === "estimated" ? "warn" : "info";
  const frOficial = c.total_usd > 0 ? (c.official_usd / c.total_usd) * 100 : 0;

  return (
    <GlassCard level={2} className="flex min-w-0 flex-col" initial={{ opacity: 0, y: 10 }} animate={{ opacity: 1, y: 0 }}>
      <CardHeader
        icon={BadgeDollarSign}
        title="Custo equivalente"
        subtitle="A assinatura não cobra por token: isto é só a referência de quanto o mesmo volume custaria na API"
        actions={
          <Badge tone={tom} icon={c.source === "official" ? undefined : FlaskConical}>
            {costSourceLabel(c.source)}
          </Badge>
        }
      />
      <div className="flex min-w-0 flex-col gap-2.5 px-4 pb-4">
        <div className="flex items-baseline gap-2">
          <span className="tabular text-2xl font-bold text-fg">{fmt.usd(c.total_usd)}</span>
          <span className="text-xs text-muted">no período filtrado</span>
        </div>

        {/* Divisão oficial × estimado. Duas cores semânticas, não a paleta categórica: a
            diferença aqui é de confiança, não de categoria. */}
        <div className="flex h-2 w-full overflow-hidden rounded-full bg-track" aria-hidden>
          <motion.div
            style={{ background: "var(--ok-text)" }}
            initial={{ width: 0 }}
            animate={{ width: `${frOficial}%` }}
            transition={{ duration: 0.6 }}
          />
          <motion.div
            style={{ background: "var(--warn-text)" }}
            initial={{ width: 0 }}
            animate={{ width: `${100 - frOficial}%` }}
            transition={{ duration: 0.6 }}
          />
        </div>

        <div className="grid gap-x-4 gap-y-1.5 text-sm [grid-template-columns:repeat(auto-fill,minmax(150px,1fr))]">
          <Tooltip content={`Total que o próprio CLI gravou no cost-state de ${fmt.int(c.sessions_official)} conversa(s) inteiramente dentro do período.`}>
            <span className="flex min-w-0 cursor-help flex-col">
              <span className="inline-flex items-center gap-1.5 text-xs text-muted">
                <span className="h-2 w-2 rounded-[2px]" style={{ background: "var(--ok-text)" }} aria-hidden />
                Oficial (cost-state)
              </span>
              <span className="tabular font-semibold">{fmt.usd(c.official_usd)}</span>
              <span className="text-2xs text-muted">{fmt.int(c.sessions_official)} conversa(s)</span>
            </span>
          </Tooltip>
          <Tooltip content={`Estimado pela tabela de preços para ${fmt.int(c.sessions_estimated)} conversa(s) que o cost-state não cobre inteiras.`}>
            <span className="flex min-w-0 cursor-help flex-col">
              <span className="inline-flex items-center gap-1.5 text-xs text-muted">
                <span className="h-2 w-2 rounded-[2px]" style={{ background: "var(--warn-text)" }} aria-hidden />
                <FlaskConical size={11} className="shrink-0" aria-label="estimativa" />
                Estimado (preços)
              </span>
              <span className="tabular font-semibold">{fmt.usd(c.estimated_usd)}</span>
              <span className="text-2xs text-muted">{fmt.int(c.sessions_estimated)} conversa(s)</span>
            </span>
          </Tooltip>
        </div>

        {c.source !== "official" && (
          <p className="text-xs text-muted">
            A parte estimada vem da tabela de preços por token e pode divergir do que a Anthropic cobraria. Para conferir o somatório contra o
            oficial, use o diagnóstico do índice no fim da página.
          </p>
        )}
      </div>
    </GlassCard>
  );
}

/* =============================================================================================
   Quem realmente rodou (`Report.by_identity`)
   ============================================================================================= */

/**
 * Identidades do Claude (e-mail + organização) que aparecem no relatório.
 *
 * Serve para o caso que motivou o campo: **uma conversa pode ter trocado de organização no
 * meio**. Aí o uso daquela conversa não é todo da mesma identidade, e só olhando os totais por
 * conta do Tandem isso ficaria invisível.
 */
export function IdentityPanel({ r, nameOf }: { r: Report; nameOf: (a: string) => string }) {
  if (!r.by_identity.length) return null;
  const total = r.by_identity.reduce((a, [, s]) => a + sumNew(s), 0);

  return (
    <GlassCard level={2} className="flex min-w-0 flex-col" initial={{ opacity: 0, y: 10 }} animate={{ opacity: 1, y: 0 }}>
      <CardHeader
        icon={Users}
        title="Quem realmente rodou"
        subtitle={
          r.by_identity.length > 1
            ? "Mais de uma identidade do Claude no período — uma conversa pode ter trocado de organização no meio"
            : "Identidade do Claude que a transcrição declarou"
        }
      />
      <div className="flex min-w-0 flex-col gap-2 px-4 pb-4">
        {r.by_identity.map(([id, s], i) => {
          const v = sumNew(s);
          return (
            <div key={`${id.account_uuid}-${id.organization_uuid}-${i}`} className="flex min-w-0 flex-col">
              <div className="flex min-w-0 items-baseline justify-between gap-2">
                <span className="flex min-w-0 items-center gap-1.5 text-sm">
                  <IdCard size={13} className="shrink-0 text-muted" />
                  <span className="ellipsis">{id.label || "identidade não configurada"}</span>
                  {!id.declared && (
                    <Tooltip content="Esta linha não veio de dono declarado: é o palpite pela pasta.">
                      <Badge tone="warn" icon={FlaskConical}>
                        estimada
                      </Badge>
                    </Tooltip>
                  )}
                </span>
                <span className="tabular shrink-0 text-sm">{fmt.compact(v)}</span>
              </div>
              <div className="flex items-baseline justify-between gap-2 text-2xs text-muted">
                <span className="ellipsis">
                  atribuída à conta <span className="text-fg-2">{nameOf(id.account)}</span>
                  {id.account_uuid && ` · ${id.account_uuid.slice(0, 8)}`}
                </span>
                <span className="tabular shrink-0">{fmt.int(s.requests)} req.</span>
              </div>
              <RankBar percent={total > 0 ? (v / total) * 100 : 0} delay={i * 0.05} />
            </div>
          );
        })}
      </div>
    </GlassCard>
  );
}
