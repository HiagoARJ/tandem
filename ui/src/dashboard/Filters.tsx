/**
 * Barra de filtros do painel: contas, projeto, modelo, período, granularidade e o interruptor
 * "só o declarado".
 *
 * Porte de `FilterBar` em `ui-leptos/src/dashboard/mod.rs`. Duas diferenças:
 * - os segmentados são o `Segmented` do design system, então a pílula ativa **desliza** entre as
 *   opções (`layoutId` do Framer) em vez de aparecer do nada no lugar novo;
 * - tem o filtro `declared_only`, que é novo no backend: ele descarta o uso sem dono declarado
 *   na transcrição (o palpite pela pasta), e é como se confere o número sem estimativa.
 *
 * **A barra NÃO é pregada no topo**, e era. A auditoria mediu o custo: a 900 px ela quebra em
 * quatro linhas (~170 px, um quinto da altura) e ficava por cima de tudo ao rolar, cobrindo o
 * título das seções. Quem orienta a rolagem agora é o índice de seções da página (uma linha só,
 * pregado, com o resumo do recorte e um atalho de volta para cá) — ver `UsagePage.tsx`.
 * Vidro aqui é legítimo: é um contêiner, não uma linha de lista.
 */

import { Check, FilterX } from "lucide-react";
import { useMemo } from "react";
import { cn } from "../lib/cn";
import { Badge, Dot } from "../components/Badge";
import { Button } from "../components/Button";
import { Segmented, Select } from "../components/controls";
import { Tooltip } from "../components/Tooltip";
import * as fmt from "./fmt";
import type { Facet, Facets, Granularity, ReportFilter } from "./types";

/** Estado dos filtros. Fica na página (`useState`), não num store: é estado de tela. */
export interface FilterState {
  /** Vazio = todas as contas. */
  accounts: string[];
  /** Prefixo de pasta do projeto (vazio = todos). */
  project: string;
  /** Prefixo do id do modelo (vazio = todos). */
  model: string;
  period: string;
  /** "AAAA-MM-DD" (só com `period = "custom"`). */
  customFrom: string;
  customTo: string;
  gran: Granularity;
  declaredOnly: boolean;
}

export function initialFilters(): FilterState {
  const agora = Math.floor(Date.now() / 1000);
  return {
    accounts: [],
    project: "",
    model: "",
    period: "7d",
    customFrom: fmt.tsToDateInput(agora - 14 * 86400),
    customTo: fmt.tsToDateInput(agora),
    gran: "day",
    declaredOnly: false,
  };
}

const PERIODOS = [
  { value: "24h", label: "24h" },
  { value: "7d", label: "7 dias" },
  { value: "30d", label: "30 dias" },
  { value: "90d", label: "90 dias" },
  { value: "all", label: "Tudo" },
  { value: "custom", label: "Personalizado" },
];

const GRANS: { value: Granularity; label: string }[] = [
  { value: "hour", label: "Hora" },
  { value: "day", label: "Dia" },
  { value: "week", label: "Semana" },
  { value: "month", label: "Mês" },
];

/** Granularidade que faz sentido para o período (o usuário pode trocar depois). */
export function granFor(period: string): Granularity {
  switch (period) {
    case "24h":
      return "hour";
    case "90d":
      return "week";
    case "all":
      return "month";
    default:
      return "day";
  }
}

/** Intervalo do período personalizado — o dia final entra INTEIRO (daí o `+ 86400`). */
function customRange(f: FilterState): { from: number | null; to: number | null } {
  const from = fmt.dateInputToTs(f.customFrom);
  const to = fmt.dateInputToTs(f.customTo);
  return { from, to: to == null ? null : to + 86400 };
}

/** Converte o estado da tela no filtro que o backend espera. */
export function toReportFilter(f: FilterState): ReportFilter {
  const { from, to } = f.period === "custom" ? customRange(f) : { from: null, to: null };
  return {
    accounts: f.accounts.length ? f.accounts : null,
    project: f.project || null,
    session: null,
    model: f.model || null,
    period: f.period,
    from,
    to,
    declared_only: f.declaredOnly,
  };
}

/** `(period, from, to)` para os comandos que recebem o período solto (comparação, histórico). */
export function periodArgs(f: FilterState): { period: string; from: number | null; to: number | null } {
  const { from, to } = f.period === "custom" ? customRange(f) : { from: null, to: null };
  return { period: f.period, from, to };
}

/* ---------------------------------------------------------------------------------------------
   Caminhos: o mesmo projeto com grafias diferentes
   --------------------------------------------------------------------------------------------- */

/** Caminho do Windows comparável: barras iguais, sem caixa, sem barra no fim. */
function normPath(p: string): string {
  return p.replace(/\//g, "\\").replace(/\\+$/, "").toLowerCase();
}

/**
 * Converte o caminho de um projeto na grafia **exata** que está nas facetas.
 *
 * Por que isto existe: a lista ranqueada e as facetas vêm de consultas diferentes, e o mesmo
 * projeto aparece com grafias diferentes — o ranking trouxe `c:\Users\Dev\...` e a faceta
 * `C:\Users\Dev\...`. O backend não se importa (o filtro usa `has_prefix`, que ignora caixa),
 * mas o `<select>` sim: sem uma opção com o valor idêntico, ele mostrava “Todos os projetos”
 * mesmo com o painel já filtrado. Era o bug de clicar num projeto do ranking e o seletor não
 * acompanhar.
 */
export function canonicalProject(p: string, facets: Facet[]): string {
  if (!p) return "";
  const alvo = normPath(p);
  return facets.find((f) => normPath(f.value) === alvo)?.value ?? p;
}

/**
 * Opções de projeto para um `<select>`, garantindo que o valor atual esteja entre elas.
 *
 * Mesmo depois do `canonicalProject`, um projeto pode não estar na lista: as facetas são
 * recortadas pelas contas escolhidas e cortadas em 200. Sem a opção, o `<select>` mentiria.
 */
export function projectOptions(facets: Facet[], atual: string, rotuloVazio: string): { value: string; label: string }[] {
  const opts = [
    { value: "", label: rotuloVazio },
    ...facets.slice(0, 200).map((p) => ({ value: p.value, label: `${fmt.base(p.value)} · ${fmt.compact(p.total)}` })),
  ];
  if (atual && !opts.some((o) => o.value === atual)) {
    opts.splice(1, 0, { value: atual, label: `${fmt.base(atual)} · (fora da lista)` });
  }
  return opts;
}

export function FilterBar({
  value,
  onChange,
  accounts,
  facets,
}: {
  value: FilterState;
  onChange: (f: FilterState) => void;
  accounts: { id: string; name: string; color: string }[];
  facets: Facets;
}) {
  const f = value;
  const set = (p: Partial<FilterState>) => onChange({ ...f, ...p });

  const alternarConta = (id: string) => {
    const tem = f.accounts.includes(id);
    // Trocar de conta zera o projeto: um projeto de outra conta não existe no novo recorte, e o
    // relatório voltaria vazio sem explicação.
    set({ accounts: tem ? f.accounts.filter((x) => x !== id) : [...f.accounts, id], project: "" });
  };

  const limpo = !f.accounts.length && !f.project && !f.model && f.period === "7d" && !f.declaredOnly;

  const opcoesProjeto = useMemo(() => projectOptions(facets.projects, f.project, "Todos os projetos"), [facets.projects, f.project]);
  const opcoesModelo = useMemo(
    () => [
      { value: "", label: "Todos os modelos" },
      ...facets.models.map((m) => ({ value: m.value, label: `${fmt.model(m.value)} · ${fmt.compact(m.total)}` })),
    ],
    [facets.models],
  );

  return (
    <div id="consumo-filtros" className="glass-2 flex min-w-0 scroll-mt-16 flex-wrap items-center gap-x-5 gap-y-2.5 rounded-lg px-3.5 py-2.5">
      {/* ---- contas ---- */}
      <div role="group" aria-label="Contas" className="flex min-w-0 flex-wrap items-center gap-1.5">
        <span className="text-xs text-muted">Contas</span>
        <ChipBtn on={!f.accounts.length} onClick={() => set({ accounts: [], project: "" })}>
          Todas
        </ChipBtn>
        {accounts.map((a) => (
          <ChipBtn key={a.id} on={f.accounts.includes(a.id)} onClick={() => alternarConta(a.id)}>
            <Dot color={a.color} size={8} />
            {a.name}
          </ChipBtn>
        ))}
      </div>

      {/* ---- projeto e modelo ---- */}
      <label className="flex min-w-0 items-center gap-1.5">
        <span className="shrink-0 text-xs text-muted">Projeto</span>
        <Select
          value={f.project}
          onChange={(v) => set({ project: v })}
          options={opcoesProjeto}
          ariaLabel="Filtrar por projeto"
          className="h-8 max-w-[220px] text-sm"
        />
      </label>
      <label className="flex min-w-0 items-center gap-1.5">
        <span className="shrink-0 text-xs text-muted">Modelo</span>
        <Select
          value={f.model}
          onChange={(v) => set({ model: v })}
          options={opcoesModelo}
          ariaLabel="Filtrar por modelo"
          className="h-8 max-w-[190px] text-sm"
        />
      </label>

      {/* ---- período ---- */}
      <div className="flex min-w-0 flex-wrap items-center gap-1.5">
        <span className="text-xs text-muted">Período</span>
        <Segmented
          value={f.period}
          onChange={(p) => set({ period: p, gran: granFor(p) })}
          options={PERIODOS}
          size="sm"
          ariaLabel="Período"
        />
        {f.period === "custom" && (
          <>
            <input
              type="date"
              value={f.customFrom}
              onChange={(e) => set({ customFrom: e.target.value })}
              aria-label="Início do período"
              className="h-8 rounded-md border border-line bg-surface-2 px-2 text-sm text-fg outline-none focus:border-accent-text"
            />
            <span className="text-xs text-muted">até</span>
            <input
              type="date"
              value={f.customTo}
              onChange={(e) => set({ customTo: e.target.value })}
              aria-label="Fim do período"
              className="h-8 rounded-md border border-line bg-surface-2 px-2 text-sm text-fg outline-none focus:border-accent-text"
            />
          </>
        )}
      </div>

      {/* ---- granularidade ---- */}
      <div className="flex min-w-0 items-center gap-1.5">
        <span className="text-xs text-muted">Granularidade</span>
        <Segmented value={f.gran} onChange={(g) => set({ gran: g })} options={GRANS} size="sm" ariaLabel="Granularidade" />
      </div>

      {/* ---- só o declarado ---- */}
      <Tooltip content="Descarta o uso que a transcrição não disse de quem era (o palpite pela pasta). É como conferir o número sem nenhuma estimativa dentro.">
        <ChipBtn on={f.declaredOnly} onClick={() => set({ declaredOnly: !f.declaredOnly })}>
          {f.declaredOnly && <Check size={11} strokeWidth={3} />}
          só o declarado
        </ChipBtn>
      </Tooltip>

      <span className="flex-1" />

      {!limpo && (
        <Button size="xs" variant="ghost" icon={FilterX} onClick={() => onChange(initialFilters())}>
          Limpar
        </Button>
      )}
    </div>
  );
}

/** Pílula de filtro ligado/desligado. Usa o acento do tema quando ligada. */
function ChipBtn({ on, onClick, children }: { on: boolean; onClick: () => void; children: React.ReactNode }) {
  return (
    <button
      type="button"
      aria-pressed={on}
      onClick={onClick}
      className={cn(
        "press inline-flex h-[26px] shrink-0 cursor-pointer items-center gap-1.5 rounded-full border px-2.5 text-xs transition-colors",
        on ? "border-accent bg-accent-soft text-fg" : "border-line-strong text-fg-2 hover:bg-row-hover hover:text-fg",
      )}
    >
      {children}
    </button>
  );
}

/** Resumo do recorte, para o cabeçalho de um cartão ("7 dias · 2 contas · projeto x"). */
export function FilterSummary({ f, nameOf }: { f: FilterState; nameOf: (a: string) => string }) {
  const partes: string[] = [];
  const p = PERIODOS.find((x) => x.value === f.period);
  if (p) partes.push(f.period === "custom" ? `${f.customFrom} a ${f.customTo}` : p.label);
  partes.push(f.accounts.length ? f.accounts.map(nameOf).join(" + ") : "todas as contas");
  if (f.project) partes.push(fmt.base(f.project));
  if (f.model) partes.push(fmt.model(f.model));
  return (
    <span className="flex flex-wrap items-center gap-1.5">
      <span>{partes.join(" · ")}</span>
      {f.declaredOnly && <Badge tone="accent">só o declarado</Badge>}
    </span>
  );
}
