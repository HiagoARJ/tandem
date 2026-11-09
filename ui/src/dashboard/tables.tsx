/**
 * Tabelas ranqueadas (projetos, modelos, conversas, ferramentas) e a comparação entre contas.
 *
 * Porte de `ui-leptos/src/dashboard/tables.rs`, com duas mudanças de conteúdo por causa da
 * contagem reescrita:
 * - a coluna principal é **tokens novos** (`Sum.new_tokens`), e o processado (com leitura de
 *   cache) vira coluna secundária, porque era ele que fazia a ordenação parecer aleatória;
 * - a comparação entre contas separa as duas métricas em linhas diferentes, em vez de um
 *   "Total de tokens" que misturava as duas.
 *
 * ===== REGRA DE PERFORMANCE QUE VALE PARA TODO O ARQUIVO =====
 * **Nenhum `backdrop-filter` em linha de tabela.** Cada elemento com `backdrop-filter` é uma
 * camada de composição; 100 projetos viram 100 camadas e a rolagem morre. O vidro fica no cartão
 * que envolve a tabela; a linha usa `bg-row-hover`, que é só cor translúcida e não custa nada.
 */

import { motion } from "motion/react";
import { ExternalLink } from "lucide-react";
import { cn } from "../lib/cn";
import { relTime } from "../lib/format";
import { stagger } from "../lib/motion";
import { Dot } from "../components/Badge";
import { Tooltip } from "../components/Tooltip";
import { RankBar } from "./charts";
import * as fmt from "./fmt";
import { sumNew, sumProcessed, type CompareRow, type Sum } from "./types";

/* =============================================================================================
   Tabela ranqueada
   ============================================================================================= */

export interface RankRow {
  key: string;
  label: string;
  /** Texto secundário (caminho, conta, data). */
  sub?: string;
  /** Cor da conta, quando a linha pertence a uma. */
  color?: string;
  sum: Sum;
}

/**
 * Lista ranqueada com barra proporcional ao maior valor.
 *
 * Não é um `<table>`: é uma lista de `<button>`/`<div>` em grade. Motivo prático — o `<tr>`
 * clicável do Leptos não recebia foco pelo teclado e não dava para animar a entrada por linha.
 * O cabeçalho continua existindo como legenda de coluna.
 */
export function RankTable({
  rows,
  nameCol,
  onPick,
  pickHint,
  more = 0,
  emptyText = "Nada no período.",
}: {
  rows: RankRow[];
  nameCol: string;
  /** Torna as linhas clicáveis (filtrar por projeto/modelo, abrir conversa). */
  onPick?: (key: string) => void;
  pickHint?: string;
  /** Quantas linhas ficaram de fora do corte do backend. */
  more?: number;
  emptyText?: string;
}) {
  if (!rows.length) return <p className="text-sm text-muted">{emptyText}</p>;
  const max = Math.max(1, ...rows.map((r) => sumNew(r.sum)));
  const total = rows.reduce((a, r) => a + sumNew(r.sum), 0);

  return (
    <div className="flex min-w-0 flex-col">
      {/* Cabeçalho: as larguras batem com as da linha (grade de 4 colunas). */}
      <div className="grid items-end gap-2 border-b border-line px-2 pb-1 text-xs text-muted [grid-template-columns:1fr_66px_72px_54px]">
        <span className="ellipsis">{nameCol}</span>
        <Tooltip content="Tokens novos: entrada + saída + escrita de cache. É a métrica que ordena esta lista.">
          <span className="cursor-help text-right">novos</span>
        </Tooltip>
        <Tooltip content="Tudo que a API processou, inclusive leitura de cache. Está aqui para comparação.">
          <span className="cursor-help text-right">processado</span>
        </Tooltip>
        <Tooltip content="Custo equivalente em API (referência).">
          <span className="cursor-help text-right">US$</span>
        </Tooltip>
      </div>

      <div className="flex min-w-0 flex-col">
        {rows.map((r, i) => {
          const novos = sumNew(r.sum);
          const share = total > 0 ? (novos / total) * 100 : 0;
          const conteudo = (
            <>
              <div className="flex min-w-0 flex-col">
                <div className="flex min-w-0 items-center gap-1.5">
                  {r.color && <Dot color={r.color} size={8} />}
                  <span className="ellipsis text-sm">{r.label}</span>
                  {onPick && <ExternalLink size={11} className="shrink-0 text-muted opacity-0 transition-opacity group-hover:opacity-100" />}
                </div>
                {r.sub && <span className="ellipsis text-2xs text-muted">{r.sub}</span>}
                <RankBar percent={(novos / max) * 100} color={r.color} delay={stagger(i, 0.02, 0.2)} />
              </div>
              <span className="tabular self-start text-right text-sm">{fmt.compact(novos)}</span>
              <span className="tabular self-start text-right text-sm text-muted">{fmt.compact(sumProcessed(r.sum))}</span>
              <span className="tabular self-start text-right text-sm text-muted">{fmt.dec(r.sum.cost_usd, 2)}</span>
            </>
          );
          const grade = "group grid min-w-0 items-start gap-2 rounded-sm border-b border-line-faint px-2 py-1.5 text-left [grid-template-columns:1fr_66px_72px_54px]";
          const dica = (
            <>
              {r.label}
              {r.sub ? `\n${r.sub}` : ""}
              {`\n\n${fmt.int(novos)} tokens novos (${fmt.pctOf(share)} do mostrado)`}
              {`\n${fmt.int(sumProcessed(r.sum))} processados`}
              {`\n${fmt.int(r.sum.requests)} requisições · ${fmt.usd(r.sum.cost_usd)}`}
              {onPick && pickHint ? `\n\n${pickHint}` : ""}
            </>
          );

          return (
            <Tooltip key={r.key} content={dica} className="block min-w-0">
              {onPick ? (
                <motion.button
                  type="button"
                  onClick={() => onPick(r.key)}
                  className={cn(grade, "w-full cursor-pointer hover:bg-row-hover")}
                  initial={{ opacity: 0, x: -6 }}
                  animate={{ opacity: 1, x: 0 }}
                  transition={{ duration: 0.2, delay: stagger(i, 0.02, 0.2) }}
                >
                  {conteudo}
                </motion.button>
              ) : (
                <motion.div
                  className={cn(grade, "w-full")}
                  initial={{ opacity: 0, x: -6 }}
                  animate={{ opacity: 1, x: 0 }}
                  transition={{ duration: 0.2, delay: stagger(i, 0.02, 0.2) }}
                >
                  {conteudo}
                </motion.div>
              )}
            </Tooltip>
          );
        })}
      </div>

      {more > 0 && <p className="mt-1.5 text-xs text-muted">+ {fmt.int(more)} não exibidos (exporte a tabela para ver todos).</p>}
    </div>
  );
}

/* =============================================================================================
   Ferramentas
   ============================================================================================= */

export function ToolsTable({ tools }: { tools: [string, number][] }) {
  if (!tools.length) return <p className="text-sm text-muted">Nenhuma chamada de ferramenta no período.</p>;
  const lista = tools.slice(0, 30);
  const max = Math.max(1, ...lista.map(([, c]) => c));
  const total = tools.reduce((a, [, c]) => a + c, 0);

  return (
    <div className="flex min-w-0 flex-col">
      <div className="grid gap-2 border-b border-line px-2 pb-1 text-xs text-muted [grid-template-columns:1fr_72px]">
        <span>Ferramenta</span>
        <span className="text-right">chamadas</span>
      </div>
      {lista.map(([nome, c], i) => (
        <Tooltip key={nome} content={`${nome}\n${fmt.int(c)} chamadas · ${fmt.pctOf((c / total) * 100)} do total`} className="block min-w-0">
          <motion.div
            className="grid min-w-0 items-start gap-2 border-b border-line-faint px-2 py-1.5 [grid-template-columns:1fr_72px]"
            initial={{ opacity: 0, x: -6 }}
            animate={{ opacity: 1, x: 0 }}
            transition={{ duration: 0.2, delay: stagger(i, 0.02, 0.2) }}
          >
            <div className="flex min-w-0 flex-col">
              <span className="ellipsis font-mono text-sm">{nome}</span>
              <RankBar percent={(c / max) * 100} delay={stagger(i, 0.02, 0.2)} />
            </div>
            <span className="tabular text-right text-sm">{fmt.int(c)}</span>
          </motion.div>
        </Tooltip>
      ))}
      {tools.length > lista.length && <p className="mt-1.5 text-xs text-muted">+ {fmt.int(tools.length - lista.length)} ferramentas não exibidas.</p>}
    </div>
  );
}

/* =============================================================================================
   Comparação entre contas
   ============================================================================================= */

type Metrica = { label: string; tip?: string; of: (r: CompareRow) => string; destaque?: boolean };

const METRICAS: Metrica[] = [
  {
    label: "Tokens novos",
    tip: "Entrada + saída + escrita de cache. É a métrica principal.",
    of: (r) => fmt.compact(sumNew(r.total)),
    destaque: true,
  },
  { label: "Entrada", of: (r) => fmt.compact(r.total.tokens.input) },
  { label: "Saída", of: (r) => fmt.compact(r.total.tokens.output) },
  { label: "Thinking", of: (r) => fmt.compact(r.total.tokens.thinking) },
  { label: "Escrita de cache (5m + 1h)", of: (r) => fmt.compact(r.total.tokens.cache_write_5m + r.total.tokens.cache_write_1h) },
  { label: "Leitura de cache", tip: "Contexto relido: não pesa no plano.", of: (r) => fmt.compact(r.total.tokens.cache_read) },
  { label: "Processado (com cache)", of: (r) => fmt.compact(sumProcessed(r.total)) },
  { label: "Requisições", of: (r) => fmt.int(r.total.requests) },
  { label: "Conversas", of: (r) => fmt.int(r.sessions) },
  { label: "Acerto de cache", of: (r) => fmt.ratio(r.cache_hit_ratio) },
  { label: "Custo equivalente", of: (r) => fmt.usd(r.total.cost_usd) },
  { label: "Média por hora ativa", of: (r) => fmt.compact(r.averages.per_active_hour) },
  { label: "Média por hora corrida", of: (r) => fmt.compact(r.averages.per_elapsed_hour) },
  { label: "Média por dia ativo", of: (r) => fmt.compact(r.averages.per_active_day) },
  { label: "Média por dia corrido", of: (r) => fmt.compact(r.averages.per_calendar_day) },
  { label: "Média por semana", of: (r) => fmt.compact(r.averages.per_week) },
  { label: "Por requisição", of: (r) => fmt.compact(r.averages.per_request) },
  { label: "Por conversa", of: (r) => fmt.compact(r.averages.per_session) },
  { label: "Horas / dias ativos", of: (r) => `${fmt.int(r.averages.active_hours)} h / ${fmt.int(r.averages.active_days)} d` },
  { label: "Hora de pico", of: (r) => (r.peaks.hour ? `${fmt.peakLabel(r.peaks.hour[0])} (${fmt.compact(r.peaks.hour[1])})` : "—") },
  { label: "Dia de pico", of: (r) => (r.peaks.day ? `${fmt.peakLabel(r.peaks.day[0])} (${fmt.compact(r.peaks.day[1])})` : "—") },
  { label: "Modelo principal", of: (r) => (r.top_model ? fmt.model(r.top_model) : "—") },
  { label: "Projeto principal", of: (r) => (r.top_project ? fmt.base(r.top_project) : "—") },
  { label: "Buscas / fetches web", of: (r) => `${fmt.int(r.web_search)} / ${fmt.int(r.web_fetch)}` },
];

/**
 * Métricas nas linhas, contas (e a linha **Total**) nas colunas.
 *
 * A rolagem horizontal fica num contêiner próprio, e o cabeçalho da métrica é "pregado" à
 * esquerda (`sticky`) para não sumir ao rolar com várias contas. `backdrop-filter` seria o jeito
 * óbvio de dar fundo a essa coluna pregada — e é exatamente o que não se pode fazer numa tabela
 * rolável; então ela usa `--glass-tint` como cor sólida.
 */
export function CompareTable({ rows }: { rows: CompareRow[] }) {
  if (rows.length <= 1) return <p className="text-sm text-muted">Sem dados para comparar.</p>;
  // A última linha é sempre o "total" (o backend a acrescenta no fim).
  const grand = Math.max(1, sumNew(rows[rows.length - 1]!.total));

  return (
    <div className="min-w-0 overflow-x-auto">
      <table className="min-w-full border-collapse text-sm">
        <thead>
          <tr>
            <th className="sticky left-0 z-10 bg-[var(--glass-tint)] px-3 py-1.5 text-left" />
            {rows.map((r) => {
              const total = r.account === "total";
              const share = (sumNew(r.total) / grand) * 100;
              return (
                <th key={r.account} className={cn("px-3 py-1.5 text-right align-bottom whitespace-nowrap", total && "bg-surface-2 font-semibold")}>
                  <div className="inline-flex items-center gap-1.5">
                    {!total && <Dot color={r.color} size={8} />}
                    {r.name}
                  </div>
                  {!total && (
                    <Tooltip content={`${fmt.pctOf(share)} dos tokens novos do total`}>
                      <div className="mt-1.5 h-1 w-full overflow-hidden rounded-full bg-track">
                        <motion.div
                          className="h-full"
                          style={{ background: r.color }}
                          initial={{ width: 0 }}
                          animate={{ width: `${Math.min(100, share)}%` }}
                          transition={{ duration: 0.6 }}
                        />
                      </div>
                    </Tooltip>
                  )}
                </th>
              );
            })}
          </tr>
        </thead>
        <tbody>
          {METRICAS.map((m) => (
            <tr key={m.label} className="border-b border-line-faint last:border-0 hover:bg-row-hover">
              <th
                scope="row"
                className={cn(
                  "sticky left-0 z-10 bg-[var(--glass-tint)] px-3 py-1.5 text-left font-normal whitespace-nowrap",
                  m.destaque ? "font-semibold text-fg" : "text-fg-2",
                )}
              >
                {m.tip ? (
                  <Tooltip content={m.tip}>
                    <span className="cursor-help">{m.label}</span>
                  </Tooltip>
                ) : (
                  m.label
                )}
              </th>
              {rows.map((r) => (
                <td
                  key={r.account}
                  className={cn(
                    "tabular px-3 py-1.5 text-right whitespace-nowrap",
                    r.account === "total" && "bg-surface-2 font-semibold",
                    m.destaque && "font-semibold",
                  )}
                >
                  {m.of(r)}
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/* =============================================================================================
   Linha de conversa (helper da página)
   ============================================================================================= */

/** Texto secundário de uma conversa: pasta e quando foi atualizada. */
export function sessionSub(cwd: string | null | undefined, updated: string | null | undefined): string | undefined {
  const p = cwd ? fmt.base(cwd) : undefined;
  const u = updated ? relTime(updated) : undefined;
  if (p && u) return `${p} · ${u}`;
  return p ?? u;
}
