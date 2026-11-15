/**
 * Tela "Consumo": limites por conta, reconciliação plano × tokens, filtros, KPIs, médias e picos,
 * gráficos (série empilhada, % dos limites, blocos de 5h, heatmap), rankings, comparação entre
 * contas, exportação e alertas.
 *
 * Porte de `ui-leptos/src/dashboard/mod.rs` para React, com o design system novo. As peças estão
 * em `src/dashboard/`:
 *   `types.ts` (tipos) · `fmt.ts` (números pt-BR) · `api.ts` (comandos) · `store.ts` (hub)
 *   `Filters.tsx` · `LimitCards.tsx` · `Kpis.tsx` · `charts.tsx` · `tables.tsx`
 *   `PlanPanel.tsx` · `IndexPanel.tsx` · `settings.tsx` · `MiniLimitsLive.tsx`
 *
 * ===== A ORDEM DA PÁGINA É UM ARGUMENTO, NÃO UM ACIDENTE =====
 *
 * 1. **progresso da indexação** — enquanto o índice está sendo construído, todo número abaixo
 *    está incompleto, e isso tem que ser a primeira coisa na tela;
 * 2. **limites por conta** — é a pergunta "posso continuar trabalhando agora?";
 * 3. **quanto do plano isto consumiu** (`metrics_plan`) — a pergunta que o usuário mais queria
 *    responder, com a incerteza explícita. Vem antes dos KPIs de propósito;
 * 4. **de onde vem o número** (atribuição) e **custo com origem** — antes dos totais, porque
 *    mudam como ler os totais;
 * 5. KPIs, médias, gráficos, rankings, comparação;
 * 6. exportação, alertas e manutenção do índice.
 *
 * ===== ROLAGEM =====
 * A raiz é o `<Page>` do design system, que já é o contêiner de rolagem e aplica a camada
 * `.layer` sobre o Mica. Todo flex do caminho leva `min-h-0`/`min-w-0`: sem isso o conteúdo
 * passa da altura da janela e o rodapé simplesmente desaparece — foi o bug que o usuário
 * reportou na tela de Contas.
 */

import { AnimatePresence, motion } from "motion/react";
import {
  ArrowUp,
  BarChart3,
  Blocks,
  CalendarRange,
  CalendarX,
  FileSearch,
  FilterX,
  FolderTree,
  Hammer,
  Inbox,
  Layers,
  LineChart,
  Loader2,
  RefreshCw,
  Scale3d,
  Table,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { toast } from "sonner";
import { Button } from "../components/Button";
import { CardHeader, EmptyState, ErrorBox, GlassCard, Page, Section, SkeletonRows } from "../components/Glass";
import { errMsg } from "../lib/tauri";
import { viewSwap, viewVariants } from "../lib/motion";
import { fail, useApp } from "../stores/app";
import { useFx } from "../stores/theme";
import { metrics } from "../dashboard/api";
import { BlocksChart, Heatmap, LimitHistory, StackedTokens } from "../dashboard/charts";
import {
  canonicalProject,
  FilterBar,
  FilterSummary,
  granFor,
  initialFilters,
  periodArgs,
  toReportFilter,
  type FilterState,
} from "../dashboard/Filters";
import * as fmt from "../dashboard/fmt";
import { IndexPanel, IndexProgress, IndexSummary } from "../dashboard/IndexPanel";
import { AttributionPanel, AveragesPanel, CostPanel, IdentityPanel, Kpis } from "../dashboard/Kpis";
import { ActiveBlocks, LimitCards } from "../dashboard/LimitCards";
import { PlanPanel } from "../dashboard/PlanPanel";
import { irPara, SectionNav, type SecaoNav } from "../dashboard/SectionNav";
import { AlertsPanel, ExportPanel } from "../dashboard/settings";
import { GuardPanel } from "../dashboard/GuardPanel";
import { useMetrics } from "../dashboard/store";
import { CompareTable, RankTable, sessionSub, ToolsTable, type RankRow } from "../dashboard/tables";
import { sumNew, type CompareRow, type Facets, type Prefs, type Report, type SnapPoint } from "../dashboard/types";

/** Camadas escondidas no gráfico empilhado, no primeiro carregamento. */
function camadasIniciais(): Set<string> {
  // A leitura de cache começa ESCONDIDA. Ela é ~39x maior que os tokens novos nos dados reais:
  // empilhada, achataria todo o resto num fio de 2 px. Um clique na legenda mostra.
  return new Set(["cread"]);
}

export function UsagePage() {
  const accounts = useApp((s) => s.accounts);
  const colorOf = useApp((s) => s.colorOf);
  const abrir = useApp((s) => s.open);
  const dataTick = useMetrics((s) => s.dataTick);
  const limitsTick = useMetrics((s) => s.limitsTick);
  const indexando = useMetrics((s) => s.status.indexing);

  const [filtros, setFiltros] = useState<FilterState>(initialFilters);
  const [report, setReport] = useState<Report | null>(null);
  const [erro, setErro] = useState<string | null>(null);
  const [carregando, setCarregando] = useState(false);
  const [compare, setCompare] = useState<CompareRow[]>([]);
  const [historico, setHistorico] = useState<SnapPoint[]>([]);
  const [facets, setFacets] = useState<Facets>({ projects: [], models: [] });
  const [prefs, setPrefs] = useState<Prefs | null>(null);
  const [escondidas, setEscondidas] = useState<Set<string>>(camadasIniciais);

  const nameOf = useCallback((id: string) => accounts.find((a) => a.id === id)?.name ?? id, [accounts]);

  /* ---------------------------------------------------------------------------------------------
     Relatório principal
     --------------------------------------------------------------------------------------------- */

  // Sequência para descartar a resposta de um filtro antigo: sem isso, uma consulta lenta de
  // "Tudo" voltando depois de uma rápida de "24h" sobrescreveria a tela com o dado errado.
  const seq = useRef(0);

  useEffect(() => {
    const n = ++seq.current;
    const f = toReportFilter(filtros);
    setCarregando(true);
    void (async () => {
      try {
        const r = await metrics.report(f, filtros.gran);
        if (seq.current !== n) return;
        setReport(r);
        setErro(null);
      } catch (e) {
        if (seq.current !== n) return;
        setErro(errMsg(e));
      } finally {
        if (seq.current === n) setCarregando(false);
      }
    })();
  }, [filtros, dataTick]);

  // Comparação entre contas (depende só das contas e do período).
  const { period, from, to } = useMemo(() => periodArgs(filtros), [filtros]);
  const contasFiltro = useMemo(() => (filtros.accounts.length ? filtros.accounts : null), [filtros.accounts]);

  useEffect(() => {
    void (async () => {
      try {
        setCompare(await metrics.compare(contasFiltro, period, from, to));
      } catch {
        // Comparação é informação de apoio: falhar aqui não deve apagar o relatório principal.
      }
    })();
  }, [contasFiltro, period, from, to, dataTick]);

  // Histórico dos limites: muda também quando chega snapshot novo (`limitsTick`).
  useEffect(() => {
    void (async () => {
      try {
        setHistorico(await metrics.limitHistory(contasFiltro, period, from, to));
      } catch {
        /* idem */
      }
    })();
  }, [contasFiltro, period, from, to, dataTick, limitsTick]);

  // Opções dos filtros.
  useEffect(() => {
    void (async () => {
      try {
        setFacets(await metrics.facets(contasFiltro));
      } catch {
        /* idem */
      }
    })();
  }, [contasFiltro, dataTick]);

  useEffect(() => {
    void metrics
      .getPrefs()
      .then(setPrefs)
      .catch(() => undefined);
  }, []);

  /* ---------------------------------------------------------------------------------------------
     Ações das tabelas
     --------------------------------------------------------------------------------------------- */

  /** Abre a conversa numa aba de chat. */
  const abrirConversa = useCallback(
    (id: string) => {
      const info = report?.sessions_info[id];
      if (!info?.path || !info.cwd) {
        toast.error("Não encontrei o arquivo desta conversa (pode ter sido apagada).");
        return;
      }
      abrir({
        kind: "chat",
        target: { account: info.account, project: info.cwd, session: { id, path: info.path, title: info.title } },
      });
    },
    [report, abrir],
  );

  const reindexar = useCallback(async () => {
    try {
      await metrics.reindex(false);
      useMetrics.setState((s) => ({ status: { ...s.status, indexing: true } }));
      toast.info("Reindexando as conversas…");
    } catch (e) {
      fail("Reindexar", e);
    }
  }, []);

  const alternarCamada = useCallback((key: string) => {
    setEscondidas((s) => {
      const n = new Set(s);
      if (n.has(key)) n.delete(key);
      else n.add(key);
      return n;
    });
  }, []);

  /* ---------------------------------------------------------------------------------------------
     Derivados
     --------------------------------------------------------------------------------------------- */

  const faltando = useCallback((chave: string, mostrados: number) => Math.max(0, (report?.counts[chave] ?? mostrados) - mostrados), [report]);

  const linhasProjeto: RankRow[] = useMemo(
    () =>
      (report?.by_project ?? []).slice(0, 25).map(([p, s]) => ({ key: p, label: fmt.base(p), sub: p, sum: s })),
    [report],
  );

  const linhasModelo: RankRow[] = useMemo(
    () => (report?.by_model ?? []).map(([m, s]) => ({ key: m, label: fmt.model(m), sub: m, sum: s })),
    [report],
  );

  const linhasConversa: RankRow[] = useMemo(
    () =>
      (report?.by_session ?? []).slice(0, 25).map(([id, s]) => {
        const info = report?.sessions_info[id];
        return {
          key: id,
          label: info?.title ?? id,
          sub: sessionSub(info?.cwd, info?.updated),
          color: info ? colorOf(info.account) : undefined,
          sum: s,
        };
      }),
    [report, colorOf],
  );

  const linhasConta: RankRow[] = useMemo(
    () => (report?.by_account ?? []).map(([a, s]) => ({ key: a, label: nameOf(a), color: colorOf(a), sum: s })),
    [report, nameOf, colorOf],
  );

  // Intervalo do eixo X do histórico de limites, em ms (nunca passa de "agora").
  const faixaHist = useMemo(() => {
    const agora = Date.now();
    if (!report) return { from: null as number | null, to: agora };
    return { from: report.from != null ? report.from * 1000 : null, to: Math.min(report.to * 1000, agora) };
  }, [report]);

  const blocosAtivos = useMemo(
    () =>
      (report?.blocks ?? [])
        .filter((b) => b.active)
        .map((b) => ({
          account: b.account,
          start: b.start,
          end: b.end,
          burn_per_min: b.burn_per_min,
          projected_total: b.projected_total,
          active: b.active,
          anchored: b.anchored,
          novos: sumNew(b.sum),
        })),
    [report],
  );

  const temVariasContas = linhasConta.length > 1;
  const statusIndice = useMetrics((s) => s.status);
  const { reduced } = useFx();

  /**
   * Sem nenhuma requisição no recorte. Antes, a página desenhava ~4.300 px de zeros nesse caso
   * (12 cartões "0", gráficos com eixo e nada dentro, a comparação com 25 linhas de zero). Agora
   * vira UM estado vazio que diz por quê, e os limites continuam aparecendo — eles existem mesmo
   * sem token nenhum indexado.
   */
  const semUso = !!report && report.total.requests === 0;

  /**
   * O plano abre COM resposta. Sem projeto no filtro da página, o painel recebe o projeto que mais
   * consumiu no período — antes ele abria pedindo para escolher um, e a pergunta que o usuário mais
   * queria responder ficava sem resposta na primeira olhada. A grafia vem da faceta
   * (`canonicalProject`), senão o seletor do painel não reconheceria o valor.
   */
  const projetoTopo = useMemo(() => {
    const top = report?.by_project[0]?.[0];
    return top ? canonicalProject(top, facets.projects) : "";
  }, [report, facets.projects]);
  const projetoDoPlano = filtros.project || projetoTopo;

  const secoes: SecaoNav[] = useMemo(
    () =>
      semUso
        ? [
            { id: "sec-limites", rotulo: "Limites" },
            { id: "sec-sem-uso", rotulo: "Período" },
            { id: "sec-ajustes", rotulo: "Exportar e alertas" },
            { id: "sec-indice", rotulo: "Índice" },
          ]
        : [
            { id: "sec-limites", rotulo: "Limites" },
            { id: "sec-plano", rotulo: "Quanto do plano" },
            { id: "sec-procedencia", rotulo: "Procedência" },
            { id: "sec-periodo", rotulo: "No período" },
            { id: "sec-graficos", rotulo: "Gráficos" },
            { id: "sec-rankings", rotulo: "Projetos e conversas" },
            { id: "sec-comparacao", rotulo: "Comparação" },
            { id: "sec-ajustes", rotulo: "Exportar e alertas" },
            { id: "sec-indice", rotulo: "Índice" },
          ],
    [semUso],
  );

  return (
    <Page maxWidth={1280} bodyClassName="gap-4">
      {/* ---- cabeçalho ---- */}
      <header className="flex min-w-0 flex-wrap items-start justify-between gap-3">
        <div className="min-w-0">
          <h2 className="text-2xl font-semibold text-fg">Consumo</h2>
          <p className="mt-0.5 text-sm text-muted">
            <IndexSummary />
          </p>
        </div>
        <div className="flex shrink-0 items-center gap-2">
          <AnimatePresence>
            {carregando && (
              <motion.span
                initial={{ opacity: 0 }}
                animate={{ opacity: 1 }}
                exit={{ opacity: 0 }}
                className="flex items-center gap-1.5 text-xs text-muted"
              >
                <Loader2 size={13} className="animate-spin" />
                carregando
              </motion.span>
            )}
          </AnimatePresence>
          <Button variant="subtle" size="sm" icon={RefreshCw} onClick={() => void reindexar()} disabled={indexando}>
            Reindexar
          </Button>
        </div>
      </header>

      {/* ---- índice de seções (a única coisa pregada no topo) ---- */}
      <SectionNav secoes={secoes} chave={report?.generated_ms ?? 0} resumo={<FilterSummary f={filtros} nameOf={nameOf} />} />

      {/* ---- 1. progresso da indexação ---- */}
      <IndexProgress />

      {/* ---- 2. limites por conta: "quanto ainda tenho, e vou estourar?" ---- */}
      <div id="sec-limites" className="scroll-mt-16">
        <Section title="Limites do plano" description="Cada conta abre com o veredito; o detalhe de cada janela vem embaixo">
          <LimitCards />
        </Section>
      </div>

      {/* ---- filtros (não pregados: quem orienta a rolagem é o índice de seções) ---- */}
      <FilterBar value={filtros} onChange={setFiltros} accounts={accounts} facets={facets} />

      {erro && <ErrorBox>{erro}</ErrorBox>}

      {/* Esqueleto só na PRIMEIRA carga: nas trocas de filtro a tela antiga fica, com o
          indicador "carregando" no cabeçalho — piscar a página inteira a cada clique é pior. */}
      {!report ? (
        <GlassCard level={2} className="p-4">
          <SkeletonRows rows={8} />
        </GlassCard>
      ) : semUso ? (
        <div id="sec-sem-uso" className="scroll-mt-16">
          <SemUso
            indexando={indexando}
            indiceVazio={statusIndice.total_events <= 0}
            filtrado={!!(filtros.accounts.length || filtros.project || filtros.model || filtros.declaredOnly)}
            periodo={filtros.period}
            onLimpar={() => setFiltros({ ...initialFilters(), period: filtros.period, gran: filtros.gran })}
            onPeriodo={(p) => setFiltros({ ...filtros, period: p, gran: granFor(p) })}
            onReindexar={() => void reindexar()}
          />
        </div>
      ) : (
        <motion.div
          key="relatorio"
          variants={viewVariants}
          initial="initial"
          animate="animate"
          transition={viewSwap}
          className="flex min-w-0 flex-col gap-4"
        >
          {/* ---- 3. a resposta que o usuário mais queria ---- */}
          <div id="sec-plano" className="scroll-mt-16">
            <PlanPanel
              accounts={accounts}
              projects={facets.projects}
              project={projetoDoPlano}
              sugerido={!filtros.project && !!projetoTopo}
              period={period}
              nameOf={nameOf}
              colorOf={colorOf}
            />
          </div>

          {/* ---- 4. procedência antes dos totais ---- */}
          <div id="sec-procedencia" className="grid min-w-0 scroll-mt-16 gap-4 [grid-template-columns:repeat(auto-fit,minmax(340px,1fr))]">
            <AttributionPanel r={report} declaredOnly={filtros.declaredOnly} onDeclaredOnly={(v) => setFiltros({ ...filtros, declaredOnly: v })} />
            <CostPanel r={report} />
            <IdentityPanel r={report} nameOf={nameOf} />
          </div>

          {/* ---- 5. KPIs ---- */}
          <div id="sec-periodo" className="flex min-w-0 scroll-mt-16 flex-col gap-4">
            <Section title="No período" description={<FilterSummary f={filtros} nameOf={nameOf} />}>
              <Kpis r={report} />
            </Section>

            <GlassCard level={2} className="flex min-w-0 flex-col">
              <CardHeader icon={Scale3d} title="Médias e picos" subtitle="Tudo em tokens novos — é a métrica principal do relatório" />
              <div className="px-4 pb-4">
                <AveragesPanel r={report} onSession={abrirConversa} />
              </div>
            </GlassCard>
          </div>

          {/* ---- gráficos ---- */}
          <div id="sec-graficos" className="flex min-w-0 scroll-mt-16 flex-col gap-4">
            <GlassCard level={2} className="flex min-w-0 flex-col">
              <CardHeader
                icon={BarChart3}
                title="Tokens por período"
                subtitle="Clique na legenda para mostrar ou esconder uma camada. A leitura de cache começa escondida: ela é ~39x maior que os tokens novos e achataria o resto."
              />
              <div className="min-w-0 px-4 pb-4">
                <StackedTokens buckets={report.series} gran={report.granularity} hidden={escondidas} onToggle={alternarCamada} />
              </div>
            </GlassCard>

            <div className="grid min-w-0 gap-4 [grid-template-columns:repeat(auto-fit,minmax(420px,1fr))]">
              <GlassCard level={2} className="flex min-w-0 flex-col">
                <CardHeader
                  icon={Blocks}
                  title="Blocos de 5h"
                  subtitle="Janela real quando a API informou o reset; reconstruída pelos horários quando não"
                />
                <div className="flex min-w-0 flex-col gap-2 px-4 pb-4">
                  <ActiveBlocks blocks={blocosAtivos} colorOf={colorOf} nameOf={nameOf} />
                  <BlocksChart blocks={report.blocks} colorOf={colorOf} nameOf={nameOf} />
                </div>
              </GlassCard>

              <GlassCard level={2} className="flex min-w-0 flex-col">
                <CardHeader icon={CalendarRange} title="Uso por dia e hora" subtitle="Tokens novos, em escala de raiz quadrada" />
                <div className="min-w-0 px-4 pb-4">
                  <Heatmap data={report.heatmap} />
                </div>
              </GlassCard>
            </div>

            <GlassCard level={2} className="flex min-w-0 flex-col">
              <CardHeader
                icon={LineChart}
                title="Limites ao longo do tempo"
                subtitle="Linha contínua: 5h · tracejada: semanal · verticais: resets · horizontais: seus limiares de alerta"
              />
              <div className="min-w-0 px-4 pb-4">
                <LimitHistory
                  points={historico}
                  from={faixaHist.from}
                  to={faixaHist.to}
                  thresholds={prefs?.thresholds ?? [50, 75, 90]}
                  colorOf={colorOf}
                  nameOf={nameOf}
                />
              </div>
            </GlassCard>
          </div>

          {/* ---- rankings ---- */}
          <div id="sec-rankings" className="flex min-w-0 scroll-mt-16 flex-col gap-4">
            {temVariasContas && (
              <GlassCard level={2} className="flex min-w-0 flex-col">
                <CardHeader icon={Layers} title="Por conta" />
                <div className="min-w-0 px-4 pb-4">
                  <RankTable rows={linhasConta} nameCol="Conta" />
                </div>
              </GlassCard>
            )}

            <div className="grid min-w-0 gap-4 [grid-template-columns:repeat(auto-fit,minmax(420px,1fr))]">
              <GlassCard level={2} className="flex min-w-0 flex-col">
                <CardHeader icon={FolderTree} title="Projetos" subtitle="Clique para filtrar o painel por este projeto" />
                <div className="min-w-0 px-4 pb-4">
                  <RankTable
                    rows={linhasProjeto}
                    nameCol="Projeto"
                    // `canonicalProject`: o ranking e as facetas trazem o mesmo caminho com
                    // grafias diferentes (`c:\…` × `C:\…`), e sem converter o seletor de projeto
                    // continuava dizendo "Todos os projetos" com o painel já filtrado.
                    onPick={(p) => setFiltros({ ...filtros, project: canonicalProject(p, facets.projects) })}
                    pickHint="Clique para filtrar por este projeto"
                    more={faltando("projects", linhasProjeto.length)}
                  />
                </div>
              </GlassCard>

              <GlassCard level={2} className="flex min-w-0 flex-col">
                <CardHeader icon={Table} title="Modelos" subtitle="Clique para filtrar o painel por este modelo" />
                <div className="min-w-0 px-4 pb-4">
                  <RankTable
                    rows={linhasModelo}
                    nameCol="Modelo"
                    onPick={(m) => setFiltros({ ...filtros, model: m })}
                    pickHint="Clique para filtrar por este modelo"
                  />
                </div>
              </GlassCard>

              <GlassCard level={2} className="flex min-w-0 flex-col">
                <CardHeader icon={Table} title="Conversas" subtitle="Clique para abrir a conversa numa aba" />
                <div className="min-w-0 px-4 pb-4">
                  <RankTable
                    rows={linhasConversa}
                    nameCol="Conversa"
                    onPick={abrirConversa}
                    pickHint="Clique para abrir a conversa numa aba"
                    more={faltando("sessions", linhasConversa.length)}
                  />
                </div>
              </GlassCard>

              <GlassCard level={2} className="flex min-w-0 flex-col">
                <CardHeader icon={Hammer} title="Ferramentas" subtitle="Chamadas de ferramenta no período" />
                <div className="min-w-0 px-4 pb-4">
                  <ToolsTable tools={report.tools} />
                </div>
              </GlassCard>
            </div>
          </div>

          {/* ---- comparação entre contas ---- */}
          <div id="sec-comparacao" className="scroll-mt-16">
            <GlassCard level={2} className="flex min-w-0 flex-col">
              <CardHeader
                icon={Layers}
                title="Comparação entre contas"
                subtitle="As contas escolhidas no filtro (todas, se nenhuma) e a linha Total"
              />
              <div className="min-w-0 px-4 pb-4">
                <CompareTable rows={compare} />
              </div>
            </GlassCard>
          </div>
        </motion.div>
      )}

      {/* ---- 6. exportação, alertas e índice ---- */}
      <div id="sec-ajustes" className="scroll-mt-16">
        <Section title="Exportar e alertas">
          <div className="grid min-w-0 gap-4 [grid-template-columns:repeat(auto-fit,minmax(340px,1fr))]">
            <ExportPanel filters={filtros} />
            <AlertsPanel />
            <GuardPanel />
          </div>
        </Section>
      </div>
      <div id="sec-indice" className="scroll-mt-16">
        <IndexPanel />
      </div>

      {/* Fim da página: um atalho de volta ao topo para quem chegou aqui rolando. */}
      <div className="flex justify-center">
        <Button variant="ghost" size="sm" icon={ArrowUp} onClick={() => irPara("sec-limites", !reduced)}>
          Voltar aos limites
        </Button>
      </div>
    </Page>
  );
}

/* =============================================================================================
   Sem uso no recorte
   ============================================================================================= */

const NOME_PERIODO: Record<string, string> = {
  "24h": "nas últimas 24 horas",
  "7d": "nos últimos 7 dias",
  "30d": "nos últimos 30 dias",
  "90d": "nos últimos 90 dias",
  all: "em todo o histórico",
  custom: "no período escolhido",
};

/**
 * O estado vazio diz POR QUE está vazio, porque cada causa tem um remédio diferente:
 * - **indexando** — espere (a barra de progresso está logo acima);
 * - **índice vazio** — nenhuma conversa com uso foi encontrada: reindexar, ou usar a conta;
 * - **filtro estreito** — o recorte exclui tudo: limpar os filtros;
 * - **período sem uso** — houve uso, só que não agora: alargar o período.
 */
function SemUso({
  indexando,
  indiceVazio,
  filtrado,
  periodo,
  onLimpar,
  onPeriodo,
  onReindexar,
}: {
  indexando: boolean;
  indiceVazio: boolean;
  filtrado: boolean;
  periodo: string;
  onLimpar: () => void;
  onPeriodo: (p: string) => void;
  onReindexar: () => void;
}) {
  if (indexando) {
    return (
      <EmptyState
        icon={FileSearch}
        plain
        className="glass-2 rounded-lg"
        title="Lendo as conversas"
        description="Os números aparecem assim que a primeira leitura terminar. O andamento está na barra logo acima."
      />
    );
  }
  if (indiceVazio) {
    return (
      <EmptyState
        icon={Inbox}
        plain
        className="glass-2 rounded-lg"
        title="Nenhuma conversa com uso ainda"
        description="O índice não achou nenhuma resposta do Claude nas pastas das contas. Elas aparecem aqui depois da primeira conversa. Se você já usou estas contas, reindexe."
        action={
          <Button variant="secondary" icon={RefreshCw} onClick={onReindexar}>
            Reindexar
          </Button>
        }
      />
    );
  }
  if (filtrado) {
    return (
      <EmptyState
        icon={FilterX}
        plain
        className="glass-2 rounded-lg"
        title="Nada neste recorte"
        description={`Há uso ${NOME_PERIODO[periodo] ?? "no período"}, mas nenhum com a combinação de conta, projeto, modelo e “só o declarado” escolhida.`}
        action={
          <Button variant="secondary" icon={FilterX} onClick={onLimpar}>
            Limpar os filtros
          </Button>
        }
      />
    );
  }
  return (
    <EmptyState
      icon={CalendarX}
      plain
      className="glass-2 rounded-lg"
      title={`Sem uso ${NOME_PERIODO[periodo] ?? "no período"}`}
      description="O índice tem conversas, só que fora deste período. Os limites acima continuam valendo."
      action={
        <div className="flex flex-wrap justify-center gap-2">
          {periodo !== "30d" && periodo !== "90d" && periodo !== "all" && (
            <Button variant="secondary" onClick={() => onPeriodo("30d")}>
              Ver 30 dias
            </Button>
          )}
          {periodo !== "all" && (
            <Button variant="subtle" onClick={() => onPeriodo("all")}>
              Ver todo o histórico
            </Button>
          )}
        </div>
      }
    />
  );
}
