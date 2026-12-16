/**
 * **Reconciliação plano × tokens** (`metrics_plan`) — a pergunta que o usuário mais queria
 * responder: *"este projeto comeu quantos % da minha semana?"*.
 *
 * Por isso este painel fica em DESTAQUE no topo do relatório, e não escondido num canto.
 *
 * ===== POR QUE A RESPOSTA TEM MARGEM =====
 *
 * O plano não é medido em tokens. Não existe conversão exata, e qualquer número cravado aqui
 * seria invenção. O que o backend faz é **estimar** a taxa, cruzando duas coisas que o Tandem já
 * tem: o quanto a janela andou (diferença de `utilization` entre duas medições da mesma janela, e
 * as janelas que bateram 100%) e os tokens novos do mesmo intervalo, por modelo. Com vários
 * intervalos monta um sistema `Δ% = Σ taxa_modelo × Mtok_modelo` e resolve por mínimos quadrados
 * não negativos.
 *
 * O resultado vem com `r²`, erro médio, a FAIXA observada da taxa (que nos dados reais varia até
 * 3x) e um nível de confiança. Nos dados do usuário a resposta foi **~36% ± 18**, e é assim que
 * ela aparece: o número, a margem ao lado dele com o mesmo peso visual, a faixa desenhada no anel
 * e a frase do backend explicando o que deu e o que não deu para concluir.
 *
 * O que a estimativa NÃO cobre, e está dito na tela:
 * - a janela também é consumida por uso fora do Claude Code (claude.ai, outros apps);
 * - um `resets_at` identifica a janela de uma conta só;
 * - modelo pouco usado fica com taxa mal determinada (aparece com `samples` baixo).
 *
 * `confidence = "none"` não vira número nenhum: vira a explicação de por que não dá.
 */

import { motion } from "motion/react";
import { CircleHelp, FlaskConical, Scale, TriangleAlert } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { cn } from "../lib/cn";
import { errMsg } from "../lib/tauri";
import { EASE_OUT } from "../lib/motion";
import { Badge } from "../components/Badge";
import { Button } from "../components/Button";
import { CardHeader, ErrorBox, GlassCard, Notice, Skeleton } from "../components/Glass";
import { Segmented, Select } from "../components/controls";
import { AnimatedNumber } from "../components/Meter";
import { Tooltip } from "../components/Tooltip";
import { metrics } from "./api";
import { Ring } from "./charts";
import * as fmt from "./fmt";
import { projectOptions } from "./Filters";
import { useMetrics } from "./store";
import { confidenceLabel, confidenceTone, type Facet, type PlanResult } from "./types";

/** Tipos de janela que a reconciliação sabe estimar. */
const JANELAS = [
  { value: "five_hour", label: "sessão (5h)" },
  { value: "seven_day", label: "semana" },
] as const;

type Janela = (typeof JANELAS)[number]["value"];

export function PlanPanel({
  accounts,
  projects,
  /** Projeto escolhido no filtro da página (ou o que mais consumiu): o painel começa com ele. */
  project,
  /** `project` não foi o usuário quem escolheu: é o que mais consumiu no período. */
  sugerido = false,
  period,
  nameOf,
  colorOf,
}: {
  accounts: { id: string; name: string }[];
  projects: Facet[];
  project: string;
  sugerido?: boolean;
  period: string;
  nameOf: (a: string) => string;
  colorOf: (a: string) => string;
}) {
  const dataTick = useMetrics((s) => s.dataTick);
  const [conta, setConta] = useState("");
  const [janela, setJanela] = useState<Janela>("seven_day");
  const [proj, setProj] = useState(project);
  const [res, setRes] = useState<PlanResult | null>(null);
  const [erro, setErro] = useState<string | null>(null);
  const [carregando, setCarregando] = useState(false);

  // Primeira conta da configuração como padrão, e segue o projeto do filtro da página.
  useEffect(() => {
    if (!conta && accounts.length) setConta(accounts[0]!.id);
  }, [accounts, conta]);
  useEffect(() => setProj(project), [project]);

  const rodar = useCallback(async () => {
    if (!conta) return;
    setCarregando(true);
    setErro(null);
    try {
      setRes(await metrics.plan(conta, janela, proj, period));
    } catch (e) {
      setErro(errMsg(e));
      setRes(null);
    } finally {
      setCarregando(false);
    }
  }, [conta, janela, proj, period]);

  useEffect(() => {
    void rodar();
  }, [rodar, dataTick]);

  const rec = res?.reconciliation;
  const share = res?.project_share ?? null;
  const tom = rec ? confidenceTone(rec.confidence) : "neutral";
  const nomeJanela = janela === "five_hour" ? "sessão de 5h" : "semana";
  const nomeJanelaPlural = janela === "five_hour" ? "sessões de 5h" : "semanas";
  /**
   * A estimativa passou de uma janela inteira.
   *
   * Acontece sempre que o período filtrado é mais longo que a janela — 7 dias de tokens contra a
   * janela de 5h deu **467%** nos dados reais. Não é defeito: é "o equivalente a 4,7 sessões de
   * 5h". Mas mostrado como percentual num anel que satura em 100%, parecia defeito; então acima
   * de 100% a resposta vira múltiplo de janelas, e a frase explica o descompasso.
   */
  const excede = !!share && share.percent > 100;

  return (
    <GlassCard
      level={3}
      className="flex min-w-0 flex-col"
      // Entra um pouco maior que os outros: é o destaque da tela.
      initial={{ opacity: 0, y: 14, scale: 0.99 }}
      animate={{ opacity: 1, y: 0, scale: 1 }}
      transition={{ duration: 0.4, ease: EASE_OUT }}
    >
      <CardHeader
        icon={Scale}
        title="Quanto do plano isto consumiu"
        subtitle="Reconciliação plano × tokens: o plano não é medido em tokens, então a resposta é uma estimativa com margem"
        actions={
          <>
            {rec && (
              <Tooltip
                content={`${confidenceLabel(rec.confidence)}\n${fmt.int(rec.samples.length)} intervalo(s) usado(s) no ajuste · erro médio ${fmt.dec(rec.mean_abs_error, 1)} pontos percentuais`}
              >
                <Badge tone={tom === "neutral" ? "neutral" : tom} icon={FlaskConical}>
                  {confidenceLabel(rec.confidence)}
                </Badge>
              </Tooltip>
            )}
            <Button size="xs" variant="subtle" onClick={() => void rodar()} loading={carregando}>
              Recalcular
            </Button>
          </>
        }
      />

      {/* Controles próprios: a pergunta é "deste projeto, nesta conta, nesta janela". */}
      <div className="flex flex-wrap items-end gap-x-4 gap-y-2 px-4 pb-3">
        <label className="flex min-w-0 flex-col gap-1">
          <span className="text-xs text-muted">Conta</span>
          <Select
            value={conta}
            onChange={setConta}
            ariaLabel="Conta da reconciliação"
            options={accounts.map((a) => ({ value: a.id, label: a.name }))}
            className="h-8 text-sm"
          />
        </label>
        <label className="flex min-w-0 flex-col gap-1">
          <span className="text-xs text-muted">Janela</span>
          <Segmented
            value={janela}
            onChange={(v) => setJanela(v)}
            size="sm"
            ariaLabel="Janela da reconciliação"
            options={JANELAS.map((j) => ({ value: j.value, label: j.label }))}
          />
        </label>
        <label className="flex min-w-0 flex-1 flex-col gap-1">
          <span className="text-xs text-muted">Projeto (vazio = toda a conta)</span>
          {/* `projectOptions` garante que o projeto vindo do filtro da página apareça aqui mesmo
              quando a grafia do caminho difere da faceta, ou quando ele caiu fora do corte. */}
          <Select
            value={proj}
            onChange={setProj}
            ariaLabel="Projeto da reconciliação"
            className="h-8 w-full max-w-[380px] text-sm"
            options={projectOptions(projects, proj, "Toda a conta")}
          />
        </label>
      </div>

      <div className="flex min-w-0 flex-col gap-3 px-4 pb-4">
        {erro && <ErrorBox>{erro}</ErrorBox>}

        {carregando && !rec && (
          <div className="flex items-center gap-4">
            <Skeleton className="h-24 w-24 rounded-full" />
            <div className="flex flex-1 flex-col gap-2">
              <Skeleton className="h-6 w-2/3" />
              <Skeleton className="h-3 w-full" />
              <Skeleton className="h-3 w-4/5" />
            </div>
          </div>
        )}

        {rec && rec.confidence === "none" && (
          <Notice tone="warn">
            <span className="flex items-start gap-1.5">
              <TriangleAlert size={13} className="mt-0.5 shrink-0" />
              <span>
                <strong>Ainda não dá para estimar.</strong> {rec.note}
              </span>
            </span>
          </Notice>
        )}

        {/* O projeto foi escolhido PELA TELA (o que mais consumiu), não pelo usuário: dizer isso,
            senão parece que o painel decidiu sozinho sem avisar. */}
        {sugerido && proj === project && proj && (
          <p className="text-xs text-muted">Mostrando o projeto que mais consumiu no período. Escolha outro acima.</p>
        )}

        {/* ---- A RESPOSTA ---- */}
        {rec && rec.confidence !== "none" && (
          <>
            {share && share.new_tokens === 0 ? (
              <Notice tone="info">
                {proj ? (
                  <>
                    O projeto <strong>{fmt.base(proj)}</strong> não tem uso nesta conta no período filtrado, então não há o que estimar. Troque o
                    período ou o projeto.
                  </>
                ) : (
                  <>Sem uso nesta conta no período filtrado.</>
                )}
              </Notice>
            ) : share ? (
              <div className="flex flex-wrap items-center gap-5">
                {/* O anel mostra a estimativa; o arco translúcido por baixo é a margem, para a
                    incerteza ser visível e não só um "±" no texto.

                    ACIMA DE 100% o anel não serve: ele satura e "4,7 janelas" ficaria igual a
                    "1 janela cheia". Nesse caso o anel fica cheio, na cor de aviso, e o número
                    do meio passa a ser o MÚLTIPLO de janelas — ver `excede` abaixo. */}
                <div className="relative">
                  <Ring percent={excede ? 100 : Math.min(100, share.percent + share.margin)} color="var(--acc-soft)" size={104} thickness={10} />
                  <div className="absolute inset-0">
                    <Ring percent={excede ? 100 : share.percent} color={excede ? "var(--warn-text)" : colorOf(conta)} size={104} thickness={10}>
                      {excede ? (
                        <>
                          <AnimatedNumber value={share.percent / 100} format={(n) => `${fmt.dec(n, 1)}x`} className="text-xl font-bold text-fg" />
                          <span className="text-2xs text-muted">janelas</span>
                        </>
                      ) : (
                        <>
                          <AnimatedNumber value={share.percent} format={(n) => `${fmt.dec(n, 0)}%`} className="text-xl font-bold text-fg" />
                          <span className="text-2xs text-muted">± {fmt.dec(share.margin, 0)}</span>
                        </>
                      )}
                    </Ring>
                  </div>
                </div>

                <div className="flex min-w-0 flex-1 flex-col gap-1">
                  <p className="text-lg leading-snug font-semibold text-fg">
                    {proj ? (
                      <>
                        O projeto <span className="text-acc-text">{fmt.base(proj)}</span> consumiu
                      </>
                    ) : (
                      <>
                        A conta <span className="text-acc-text">{nameOf(conta)}</span> consumiu
                      </>
                    )}{" "}
                    {excede ? (
                      <>
                        o equivalente a <span className="tabular">~{fmt.dec(share.percent / 100, 1)}</span>{" "}
                        <span className="tabular text-fg-2">± {fmt.dec(share.margin / 100, 1)}</span> {nomeJanelaPlural}.
                      </>
                    ) : (
                      <>
                        <span className="tabular">~{fmt.dec(share.percent, 0)}%</span>{" "}
                        <span className="tabular text-fg-2">± {fmt.dec(share.margin, 0)}</span> da sua {nomeJanela}.
                      </>
                    )}
                  </p>
                  <p className="text-sm text-muted">
                    A faixa vai de{" "}
                    <span className="tabular">
                      {excede
                        ? `${fmt.dec(Math.max(0, (share.percent - share.margin) / 100), 1)}x`
                        : `${fmt.dec(Math.max(0, share.percent - share.margin), 0)}%`}
                    </span>{" "}
                    a{" "}
                    <span className="tabular">
                      {excede ? `${fmt.dec((share.percent + share.margin) / 100, 1)}x` : `${fmt.dec(share.percent + share.margin, 0)}%`}
                    </span>
                    , sobre <span className="tabular">{fmt.compact(share.new_tokens)}</span> tokens novos no período filtrado.
                  </p>

                  {/* Acima de 100% a barra de 0 a 100 não cabe; a frase e o múltiplo já dizem tudo. */}
                  {!excede && (
                    <>
                      {/* A faixa, desenhada: o traço forte é a estimativa, a barra clara é a margem. */}
                      <div className="relative mt-1 h-2.5 w-full max-w-[420px] overflow-hidden rounded-full bg-track">
                        <motion.div
                          className="absolute top-0 h-full rounded-full bg-acc-soft"
                          initial={{ width: 0 }}
                          animate={{
                            left: `${Math.max(0, Math.min(100, share.percent - share.margin))}%`,
                            width: `${Math.min(100, share.margin * 2)}%`,
                          }}
                          transition={{ duration: 0.6, ease: EASE_OUT }}
                        />
                        <motion.div
                          className="absolute top-0 h-full w-[2px]"
                          style={{ background: colorOf(conta) }}
                          initial={{ left: 0 }}
                          animate={{ left: `${Math.max(0, Math.min(100, share.percent))}%` }}
                          transition={{ duration: 0.6, ease: EASE_OUT }}
                        />
                      </div>
                      <div className="flex justify-between text-2xs text-muted">
                        <span>0% da {nomeJanela}</span>
                        <span>100%</span>
                      </div>
                    </>
                  )}

                  {/* O descompasso que gera o "acima de 100%": o período filtrado é mais longo
                      que a janela. Sem esta frase o número parece defeito. */}
                  {excede && (
                    <p className="mt-1 text-xs text-warn-text">
                      Passa de 100% porque o período filtrado é mais longo que a janela: estes tokens não couberam numa {nomeJanela} só. Para ler
                      como percentual de uma janela, escolha a janela da semana ou um período mais curto.
                    </p>
                  )}
                </div>
              </div>
            ) : (
              <Notice tone="info">
                Escolha um projeto acima para ver quanto da {nomeJanela} ele consumiu. Sem projeto, abaixo está só a taxa de conversão da conta
                inteira.
              </Notice>
            )}

            {/* ---- A TAXA E A QUALIDADE DO AJUSTE ---- */}
            {/* 150px cabe as SEIS medidas numa linha só na largura normal do painel; com 176px a
                última (`r²`) sobrava sozinha numa segunda linha e parecia um número solto. */}
            <div className="grid gap-x-4 gap-y-2 border-t border-line pt-3 text-sm [grid-template-columns:repeat(auto-fill,minmax(150px,1fr))]">
              <Tooltip content="Quanto da janela um milhão de tokens novos consome, na média dos intervalos medidos.">
                <span className="flex min-w-0 cursor-help flex-col">
                  <span className="text-xs text-muted">Taxa estimada</span>
                  <strong className="tabular font-semibold">
                    {rec.overall_percent_per_mtok != null ? `${fmt.dec(rec.overall_percent_per_mtok, 1)} %/Mtok` : "—"}
                  </strong>
                </span>
              </Tooltip>
              <Tooltip content="A menor e a maior taxa que apareceram entre os intervalos. É a margem honesta: ela não vem do erro do ajuste, vem da variação real do que foi medido.">
                <span className="flex min-w-0 cursor-help flex-col">
                  <span className="text-xs text-muted">Faixa observada</span>
                  <strong className="tabular font-semibold">
                    {rec.overall_low != null && rec.overall_high != null
                      ? `${fmt.dec(rec.overall_low, 1)} – ${fmt.dec(rec.overall_high, 1)}`
                      : "—"}
                  </strong>
                </span>
              </Tooltip>
              <Tooltip content="Qualidade do ajuste medida pelo erro relativo (1 = perfeito). Vale mais que o r² aqui: quando todos os intervalos são de janela estourada, todo valor observado é 100 e o r² fica zero por construção.">
                <span className="flex min-w-0 cursor-help flex-col">
                  <span className="text-xs text-muted">Qualidade do ajuste</span>
                  <strong className="tabular font-semibold">{fmt.dec(rec.fit_quality * 100, 0)}%</strong>
                </span>
              </Tooltip>
              <Tooltip content="Erro médio absoluto entre o quanto a janela andou e o que o ajuste previa, em pontos percentuais.">
                <span className="flex min-w-0 cursor-help flex-col">
                  <span className="text-xs text-muted">Erro médio</span>
                  <strong className="tabular font-semibold">{fmt.dec(rec.mean_abs_error, 1)} p.p.</strong>
                </span>
              </Tooltip>
              <span className="flex min-w-0 flex-col">
                <span className="text-xs text-muted">Intervalos medidos</span>
                <strong className="tabular font-semibold">{fmt.int(rec.samples.length)}</strong>
              </span>
              {/* O r² pode sair NEGATIVO (o ajuste erra mais que a média simples) e, sozinho, um
                  "-4,36" na tela parece defeito. Quando isso acontece a gente diz o que significa
                  em vez de só mostrar o número cru. */}
              <Tooltip
                content={
                  rec.r2 < 0
                    ? "r² negativo: o ajuste erra mais que simplesmente usar a média. Aqui isso é comum e não invalida a estimativa — quando quase todo intervalo vem de janela estourada, todo valor observado é 100 e o r² perde o sentido. Use a qualidade do ajuste e a faixa observada."
                    : "Coeficiente de determinação do ajuste. Olhe junto com a qualidade do ajuste, não sozinho."
                }
              >
                <span className="flex min-w-0 cursor-help flex-col">
                  <span className="text-xs text-muted">r²</span>
                  <strong className="tabular font-semibold" style={{ color: rec.r2 < 0 ? "var(--warn-text)" : undefined }}>
                    {fmt.dec(rec.r2, 2)}
                    {rec.r2 < 0 && <span className="ml-1 text-xs font-normal text-muted">(ver dica)</span>}
                  </strong>
                </span>
              </Tooltip>
            </div>

            {/* ---- TAXA POR MODELO ---- */}
            {rec.rates.length > 0 && (
              <div className="flex min-w-0 flex-col gap-1.5 border-t border-line pt-3">
                <span className="flex items-center gap-1.5 text-xs text-muted">
                  Taxa por modelo (% da janela por milhão de tokens novos)
                  <Tooltip content="Modelos diferentes pesam diferente na janela. Um modelo com poucos intervalos (samples baixo) tem taxa mal determinada — a estimativa dele é fraca.">
                    <CircleHelp size={11} className="cursor-help" />
                  </Tooltip>
                </span>
                {(() => {
                  const maxTaxa = Math.max(...rec.rates.map((x) => x.percent_per_mtok), 0.000001);
                  return rec.rates.map((m, i) => (
                    <div key={m.model} className="flex min-w-0 flex-col">
                      <div className="flex min-w-0 items-baseline justify-between gap-2 text-xs">
                        <span className="ellipsis text-fg-2">
                          {fmt.model(m.model)}
                          {m.samples < 3 && (
                            <span className="ml-1.5 text-warn-text" title="Poucos intervalos: taxa mal determinada">
                              ({fmt.int(m.samples)} intervalo{m.samples === 1 ? "" : "s"})
                            </span>
                          )}
                        </span>
                        <span className="tabular shrink-0">
                          {fmt.dec(m.percent_per_mtok, 1)} %/Mtok · {fmt.dec(m.mtok, 2)} Mtok
                        </span>
                      </div>
                      <div className="mt-1 h-[3px] w-full overflow-hidden rounded-full bg-track">
                        <motion.div
                          className="h-full rounded-full"
                          style={{ background: m.samples < 3 ? "var(--warn-text)" : "var(--acc-text)" }}
                          initial={{ width: 0 }}
                          animate={{ width: `${(m.percent_per_mtok / maxTaxa) * 100}%` }}
                          transition={{ duration: 0.5, delay: i * 0.05 }}
                        />
                      </div>
                    </div>
                  ));
                })()}
              </div>
            )}

            {/* ---- OS INTERVALOS: OBSERVADO × PREVISTO ---- */}
            {rec.samples.length > 0 && <SamplesChart rec={rec} />}
          </>
        )}

        {/* A frase do backend é a explicação em português do que deu para concluir. Fica sempre. */}
        {rec?.note && rec.confidence !== "none" && <p className="border-t border-line pt-2.5 text-xs text-muted">{rec.note}</p>}

        {rec && rec.ambiguous_windows > 0 && (
          <p className="text-xs text-warn-text">
            {fmt.int(rec.ambiguous_windows)} janela(s) foram descartadas por aparecerem em mais de uma conta (quando as duas contas dividiam a
            credencial global, a mesma janela de 5h era das duas).
          </p>
        )}

        {rec && rec.confidence !== "none" && (
          <p className="text-2xs text-muted">
            A janela também é consumida por uso fora do Claude Code (claude.ai, outros apps), e isso aparece como erro do ajuste. Um{" "}
            <code className="font-mono">resets_at</code> identifica a janela de uma conta só, então uso de outra identidade na mesma janela não entra.
          </p>
        )}
      </div>
    </GlassCard>
  );
}

/* =============================================================================================
   Observado × previsto
   ============================================================================================= */

/**
 * Um par de barras por intervalo: o quanto a janela **andou de verdade** e o quanto o ajuste
 * **previa**. É o jeito de ver, sem estatística, se a estimativa está acompanhando os dados ou
 * chutando — e o intervalo que vem de janela estourada (`hit`) aparece marcado, porque nele o
 * valor observado é 100 por definição.
 */
function SamplesChart({ rec }: { rec: NonNullable<PlanResult["reconciliation"]> }) {
  // Os mais recentes primeiro na leitura (eixo da esquerda para a direita = tempo).
  const amostras = rec.samples.slice(-24);
  const max = Math.max(1, ...amostras.flatMap((s) => [s.percent, s.predicted]));

  return (
    <div className="flex min-w-0 flex-col gap-1.5 border-t border-line pt-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <span className="text-xs text-muted">Intervalos medidos: o quanto a janela andou × o que o ajuste previa</span>
        <span className="flex items-center gap-3 text-2xs text-muted">
          <span className="inline-flex items-center gap-1.5">
            <span className="h-2.5 w-2.5 rounded-[2px] bg-cat-1" aria-hidden /> observado
          </span>
          <span className="inline-flex items-center gap-1.5">
            <span className="h-2.5 w-2.5 rounded-[2px] bg-cat-4" aria-hidden /> previsto
          </span>
        </span>
      </div>
      {/* `justify-start` + largura máxima por intervalo: com dois intervalos, `flex-1` sozinho
          esticava cada par até ocupar meia tela e o gráfico virava dois blocos gigantes. */}
      <div className="flex min-w-0 items-end justify-start gap-1.5" style={{ height: 76 }}>
        {amostras.map((s, i) => {
          const resid = s.percent - s.predicted;
          return (
            <Tooltip
              key={`${s.from}-${i}`}
              className="flex min-w-0 max-w-[58px] flex-1 items-end"
              content={
                <>
                  <div className="mb-1 font-semibold">
                    {fmt.dayTime(s.from)} → {fmt.dayTime(s.to)}
                  </div>
                  <div className="flex items-center gap-2 leading-6">
                    <span className="h-2.5 w-2.5 rounded-[2px] bg-cat-1" aria-hidden />
                    <span className="flex-1 text-muted">A janela andou</span>
                    <span className="tabular font-medium">{fmt.dec(s.percent, 1)} p.p.</span>
                  </div>
                  <div className="flex items-center gap-2 leading-6">
                    <span className="h-2.5 w-2.5 rounded-[2px] bg-cat-4" aria-hidden />
                    <span className="flex-1 text-muted">O ajuste previa</span>
                    <span className="tabular font-medium">{fmt.dec(s.predicted, 1)} p.p.</span>
                  </div>
                  <div className="flex items-center gap-2 leading-6">
                    <span className="flex-1 text-muted">Resíduo</span>
                    <span className="tabular font-medium">
                      {resid >= 0 ? "+" : ""}
                      {fmt.dec(resid, 1)} p.p.
                    </span>
                  </div>
                  <div className="flex items-center gap-2 leading-6">
                    <span className="flex-1 text-muted">Tokens novos</span>
                    <span className="tabular font-medium">{fmt.compact(s.new_tokens)}</span>
                  </div>
                  <div className="mt-1 text-2xs text-muted">
                    {s.from_source === "hit"
                      ? "Veio de uma janela que bateu 100%: o observado é 100 por definição."
                      : "Veio da diferença entre duas medições da mesma janela."}
                  </div>
                </>
              }
            >
              <span className="flex min-w-0 flex-1 cursor-help items-end gap-[2px]">
                <motion.span
                  className={cn("block min-w-[2px] flex-1 rounded-t-[2px] bg-cat-1", s.from_source === "hit" && "opacity-70")}
                  initial={{ height: 0 }}
                  animate={{ height: `${(s.percent / max) * 72}px` }}
                  transition={{ duration: 0.45, delay: i * 0.015, ease: EASE_OUT }}
                />
                <motion.span
                  className="block min-w-[2px] flex-1 rounded-t-[2px] bg-cat-4"
                  initial={{ height: 0 }}
                  animate={{ height: `${(s.predicted / max) * 72}px` }}
                  transition={{ duration: 0.45, delay: i * 0.015 + 0.04, ease: EASE_OUT }}
                />
              </span>
            </Tooltip>
          );
        })}
      </div>
      {rec.samples.length > amostras.length && (
        <p className="text-2xs text-muted">Mostrando os {amostras.length} intervalos mais recentes de {fmt.int(rec.samples.length)}.</p>
      )}
    </div>
  );
}
