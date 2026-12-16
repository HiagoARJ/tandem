/**
 * Situação do índice: **barra de progresso de verdade** durante a indexação, reindexação
 * (incremental e completa) e o diagnóstico que confere o somatório contra o `cost-state` oficial
 * do CLI.
 *
 * ===== POR QUE UMA BARRA DE VERDADE =====
 * A leitura inicial passa de 1,9 GB em 318 conversas e leva alguns segundos. Um "Indexando…" sem
 * progresso faz o painel parecer travado. O evento `metrics-progress` traz
 * `{account, files_done, files_total, bytes_read}` por conta, então a barra é real: a fração vem
 * de `files_done / files_total` e o rodapé diz qual conta está sendo lida e quantos bytes já
 * passaram.
 *
 * `IndexStatus` também expõe `guessed_events` (quantos eventos no banco não têm dono declarado)
 * e `index_version` (quando sobe, a reindexação completa acontece sozinha) — os dois aparecem
 * aqui, porque é aqui que o usuário vem quando desconfia do número.
 */

import { AnimatePresence, motion } from "motion/react";
import { Activity, CircleCheck, Database, FileSearch, RefreshCw, Stethoscope, TriangleAlert } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import { toast } from "sonner";
import { cn } from "../lib/cn";
import { ageMs, formatBytes } from "../lib/format";
import { errMsg } from "../lib/tauri";
import { collapseVariants, EASE_OUT } from "../lib/motion";
import { Badge } from "../components/Badge";
import { Button } from "../components/Button";
import { CardHeader, ErrorBox, GlassCard, Notice } from "../components/Glass";
import { ConfirmModal } from "../components/Modal";
import { AnimatedBytes, Meter } from "../components/Meter";
import { Tooltip } from "../components/Tooltip";
import { metrics } from "./api";
import * as fmt from "./fmt";
import { useMetrics } from "./store";
import type { Diagnosis } from "./types";

/* =============================================================================================
   Barra de progresso da indexação
   ============================================================================================= */

/** Depois de quanto tempo indexando o cartão de progresso aparece. */
const ESPERA_CARTAO_MS = 4000;

/**
 * A indexação em curso já passou de [`ESPERA_CARTAO_MS`]?
 *
 * Existe por causa de um salto de layout medido no app real: com uma conversa aberta, cada turno
 * dispara uma reindexação incremental curta (1,3 a 2 s). O cartão aparecia e sumia a cada uma —
 * **4 vezes em 45 s** —, empurrando a página inteira ~107 px para baixo e de volta. Quem estivesse
 * lendo via o texto pular, e o salto do índice de seções parava fora do lugar. Indexação curta
 * agora só aparece no texto do cabeçalho ("Indexando conversas…"), que não mexe em nada; o cartão
 * fica para a leitura longa — a primeira, de ~1,9 GB, e o "reindexar do zero".
 */
function useIndexacaoLonga(indexando: boolean): boolean {
  const [longa, setLonga] = useState(false);
  useEffect(() => {
    if (!indexando) {
      setLonga(false);
      return;
    }
    const t = setTimeout(() => setLonga(true), ESPERA_CARTAO_MS);
    return () => clearTimeout(t);
  }, [indexando]);
  return longa;
}

/**
 * Faixa de progresso, só em indexação longa (ver [`useIndexacaoLonga`]).
 *
 * Fica no topo do painel (e não escondida num cartão no fim): quando o índice está sendo
 * construído, os números da tela ainda estão incompletos, e isso precisa estar visível.
 */
export function IndexProgress() {
  const status = useMetrics((s) => s.status);
  const progress = useMetrics((s) => s.progress);
  const longa = useIndexacaoLonga(status.indexing);
  const nome = progress?.account || status.account;
  const feitos = progress?.files_done ?? status.files_done;
  const total = progress?.files_total ?? status.files_total;
  const bytes = progress?.bytes_read ?? status.bytes_read;
  const pct = total > 0 ? Math.min(100, (feitos / total) * 100) : 0;

  return (
    <AnimatePresence initial={false}>
      {status.indexing && longa && (
        <motion.div
          variants={collapseVariants}
          initial="initial"
          animate="animate"
          exit="exit"
          transition={{ duration: 0.25, ease: EASE_OUT }}
          className="overflow-hidden"
        >
          <GlassCard level={2} className="flex min-w-0 flex-col gap-2 p-3.5">
            <div className="flex min-w-0 flex-wrap items-center justify-between gap-2">
              <span className="flex min-w-0 items-center gap-2 text-sm">
                <FileSearch size={14} className="shrink-0 animate-pulse text-accent-text" />
                <strong className="font-semibold">Indexando as conversas</strong>
                {nome && <Badge tone="acc">{nome}</Badge>}
              </span>
              <span className="tabular shrink-0 text-xs text-muted">
                {total > 0 ? (
                  <>
                    {fmt.int(feitos)} de {fmt.int(total)} arquivos · <AnimatedBytes value={bytes} /> lidos
                  </>
                ) : (
                  <>
                    <AnimatedBytes value={bytes} /> lidos
                  </>
                )}
              </span>
            </div>
            {/* Com `files_total` ainda em 0 (a varredura da pasta não terminou) não existe fração
                honesta: a barra fica indeterminada em vez de mentir 0%. */}
            {total > 0 ? (
              <Meter percent={pct} color="var(--accent-text)" className="w-full" height={7} label="Progresso da indexação" />
            ) : (
              <div className="h-[7px] w-full overflow-hidden rounded-full bg-track" role="progressbar" aria-label="Procurando as conversas">
                <motion.div
                  className="h-full w-1/3 rounded-full bg-accent-text"
                  animate={{ x: ["-100%", "300%"] }}
                  transition={{ duration: 1.3, repeat: Infinity, ease: "easeInOut" }}
                />
              </div>
            )}
            <p className="text-xs text-muted">
              Os números abaixo ainda estão incompletos até isto terminar. A primeira leitura percorre ~1,9 GB de transcrições.
            </p>
          </GlassCard>
        </motion.div>
      )}
    </AnimatePresence>
  );
}

/* =============================================================================================
   Resumo do índice (cabeçalho da página)
   ============================================================================================= */

/** Uma linha de texto com a situação do índice, para o cabeçalho. */
export function IndexSummary() {
  const status = useMetrics((s) => s.status);
  if (status.indexing) return <>Indexando conversas…</>;
  if (status.last_run_ms <= 0) return <>Índice ainda não carregado.</>;
  return (
    <>
      Índice: <span className="tabular">{fmt.int(Math.max(0, status.total_events))}</span> eventos · atualizado {ageMs(status.last_run_ms)}
      {status.last_error ? ` · erro: ${status.last_error}` : ""}
    </>
  );
}

/* =============================================================================================
   Cartão de manutenção do índice: reindexar e diagnosticar
   ============================================================================================= */

export function IndexPanel() {
  const status = useMetrics((s) => s.status);
  const reloadStatus = useMetrics((s) => s.reloadStatus);
  const [diag, setDiag] = useState<Diagnosis | null>(null);
  const [erroDiag, setErroDiag] = useState<string | null>(null);
  const [rodando, setRodando] = useState(false);
  const [confirmaFull, setConfirmaFull] = useState(false);

  const reindexar = useCallback(
    async (full: boolean) => {
      try {
        await metrics.reindex(full);
        // Marca já como indexando: o worker só emite o primeiro progresso depois do debounce.
        useMetrics.setState((s) => ({ status: { ...s.status, indexing: true } }));
        toast.info(full ? "Índice apagado; reindexando tudo…" : "Reindexando as conversas…");
      } catch (e) {
        toast.error("Reindexar", { description: errMsg(e) });
      } finally {
        setConfirmaFull(false);
        void reloadStatus();
      }
    },
    [reloadStatus],
  );

  const diagnosticar = useCallback(async () => {
    setRodando(true);
    setErroDiag(null);
    try {
      setDiag(await metrics.diagnose());
    } catch (e) {
      setErroDiag(errMsg(e));
      setDiag(null);
    } finally {
      setRodando(false);
    }
  }, []);

  const fracaoChutada = status.total_events > 0 ? status.guessed_events / status.total_events : 0;

  return (
    <GlassCard level={2} className="flex min-w-0 flex-col" initial={{ opacity: 0, y: 10 }} animate={{ opacity: 1, y: 0 }}>
      <CardHeader
        icon={Database}
        title="Índice das conversas"
        subtitle="De onde todos os números desta tela saem"
        actions={
          <>
            <Button size="xs" variant="subtle" icon={RefreshCw} onClick={() => void reindexar(false)} disabled={status.indexing}>
              Reindexar
            </Button>
            <Tooltip content="Apaga o índice e lê tudo de novo. Leva alguns minutos (~1,9 GB de transcrições) e só é necessário quando a lógica de atribuição muda — o que normalmente acontece sozinho quando a versão do índice sobe.">
              <Button size="xs" variant="danger-outline" onClick={() => setConfirmaFull(true)} disabled={status.indexing}>
                Reindexar do zero
              </Button>
            </Tooltip>
          </>
        }
      />

      <div className="flex min-w-0 flex-col gap-2.5 px-4 pb-4">
        <div className="grid gap-x-4 gap-y-1.5 text-sm [grid-template-columns:repeat(auto-fill,minmax(160px,1fr))]">
          <span className="flex flex-col">
            <span className="text-xs text-muted">Eventos no banco</span>
            <strong className="tabular font-semibold">{fmt.int(Math.max(0, status.total_events))}</strong>
          </span>
          <Tooltip content="Eventos cuja transcrição não disse de quem eram: a conta foi decidida pela regra de pasta. É a parte estimada do índice.">
            <span className="flex cursor-help flex-col">
              <span className="text-xs text-muted">Sem dono declarado</span>
              <strong
                className="tabular font-semibold"
                style={{ color: fracaoChutada > 0.2 ? "var(--warn-text)" : undefined }}
              >
                {fmt.int(Math.max(0, status.guessed_events))} <span className="text-xs font-normal text-muted">({fmt.ratio(fracaoChutada)})</span>
              </strong>
            </span>
          </Tooltip>
          <span className="flex flex-col">
            <span className="text-xs text-muted">Última indexação</span>
            <strong className="font-semibold">{status.last_run_ms > 0 ? ageMs(status.last_run_ms) : "nunca"}</strong>
          </span>
          <span className="flex flex-col">
            <span className="text-xs text-muted">Novidades na última</span>
            <strong className="tabular font-semibold">
              {fmt.int(status.last_events)} <span className="text-xs font-normal text-muted">em {fmt.dec(status.last_duration_ms / 1000, 1)}s</span>
            </strong>
          </span>
          <Tooltip content="Versão do esquema do índice. Quando o Tandem sobe esta versão, a reindexação completa acontece automaticamente na próxima abertura.">
            <span className="flex cursor-help flex-col">
              <span className="text-xs text-muted">Versão do índice</span>
              <strong className="tabular font-semibold">v{fmt.int(status.index_version)}</strong>
            </span>
          </Tooltip>
          <span className="flex flex-col">
            <span className="text-xs text-muted">Bytes lidos</span>
            <strong className="font-semibold">{formatBytes(status.bytes_read)}</strong>
          </span>
        </div>

        {status.last_error && <ErrorBox>{status.last_error}</ErrorBox>}

        {/* ---- Diagnóstico ---- */}
        <div className="flex min-w-0 flex-col gap-2 border-t border-line pt-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <span className="flex min-w-0 flex-col">
              <span className="text-sm font-semibold">Conferência contra o CLI</span>
              <span className="text-xs text-muted">
                Compara o somatório do índice com o <code className="font-mono">cost-state</code> que o próprio Claude Code grava em cada conversa.
              </span>
            </span>
            <Button size="xs" variant="secondary" icon={Stethoscope} onClick={() => void diagnosticar()} loading={rodando}>
              Conferir agora
            </Button>
          </div>

          {erroDiag && <ErrorBox>{erroDiag}</ErrorBox>}
          {diag && <DiagnosisView d={diag} />}
        </div>
      </div>

      <ConfirmModal
        open={confirmaFull}
        onClose={() => setConfirmaFull(false)}
        onConfirm={() => void reindexar(true)}
        title="Reindexar do zero?"
        description="O índice é apagado e todas as transcrições são lidas de novo."
        confirmLabel="Apagar e reindexar"
        variant="danger"
        icon={TriangleAlert}
        tone="danger"
      >
        <p className="text-sm text-fg-2">
          São ~1,9 GB de transcrições: leva alguns minutos e os números ficam incompletos até terminar. Nenhuma conversa é alterada — o índice é só um
          cache de leitura, reconstruído a partir dos <code className="font-mono">.jsonl</code>. Normalmente isto não é necessário: quando a lógica de
          atribuição muda, a versão do índice sobe e a reindexação completa acontece sozinha.
        </p>
      </ConfirmModal>
    </GlassCard>
  );
}

/* =============================================================================================
   Resultado do diagnóstico
   ============================================================================================= */

function DiagnosisView({ d }: { d: Diagnosis }) {
  const bate = d.diverging === 0;
  const difNovos = d.official_new_tokens > 0 ? d.total_diff_ratio : 0;

  return (
    <motion.div className="flex min-w-0 flex-col gap-2" initial={{ opacity: 0, y: 6 }} animate={{ opacity: 1, y: 0 }}>
      <Notice tone={bate ? "ok" : Math.abs(difNovos) > 0.05 ? "warn" : "info"}>
        <span className="flex items-start gap-1.5">
          {bate ? <CircleCheck size={13} className="mt-0.5 shrink-0" /> : <Activity size={13} className="mt-0.5 shrink-0" />}
          <span>{d.note}</span>
        </span>
      </Notice>

      <div className="grid gap-x-4 gap-y-1.5 text-sm [grid-template-columns:repeat(auto-fill,minmax(150px,1fr))]">
        <span className="flex flex-col">
          <span className="text-xs text-muted">Conversas conferidas</span>
          <strong className="tabular font-semibold">{fmt.int(d.checked)}</strong>
        </span>
        <span className="flex flex-col">
          <span className="text-xs text-muted">Batem / divergem</span>
          <strong className="tabular font-semibold">
            <span className="text-ok-text">{fmt.int(d.ok)}</span>
            {" / "}
            <span className={cn(d.diverging > 0 && "text-warn-text")}>{fmt.int(d.diverging)}</span>
          </strong>
        </span>
        <Tooltip content="Conversas em que o cost-state cobre a conversa inteira (dá para usar o total oficial) × as que ele cobre só em parte.">
          <span className="flex cursor-help flex-col">
            <span className="text-xs text-muted">Completas / parciais</span>
            <strong className="tabular font-semibold">
              {fmt.int(d.complete)} / {fmt.int(d.partial)}
            </strong>
          </span>
        </Tooltip>
        <span className="flex flex-col">
          <span className="text-xs text-muted">Sem cost-state</span>
          <strong className="tabular font-semibold">{fmt.int(d.without_official)}</strong>
        </span>
        <span className="flex flex-col">
          <span className="text-xs text-muted">Tokens novos: oficial × índice</span>
          <strong className="tabular font-semibold">
            {fmt.compact(d.official_new_tokens)} × {fmt.compact(d.indexed_new_tokens)}
          </strong>
          <span className="text-2xs text-muted">diferença {fmt.ratio(d.total_diff_ratio)}</span>
        </span>
        <span className="flex flex-col">
          <span className="text-xs text-muted">Leitura de cache: oficial × índice</span>
          <strong className="tabular font-semibold">
            {fmt.compact(d.official_cache_read)} × {fmt.compact(d.indexed_cache_read)}
          </strong>
          <span className="text-2xs text-muted">diferença {fmt.ratio(d.cache_read_diff_ratio)}</span>
        </span>
        <span className="flex flex-col">
          <span className="text-xs text-muted">Custo: oficial × estimado</span>
          <strong className="tabular font-semibold">
            {fmt.usd(d.official_usd)} × {fmt.usd(d.estimated_usd)}
          </strong>
        </span>
      </div>

      {d.worst.length > 0 && (
        <div className="flex min-w-0 flex-col gap-1 border-t border-line pt-2">
          <span className="text-xs text-muted">Maiores divergências (conversa a conversa)</span>
          {/* Esta lista rola: nada de `backdrop-filter` em nenhuma linha dela. */}
          <div className="flex max-h-[220px] min-h-0 flex-col overflow-y-auto">
            {d.worst.map((s) => (
              <Tooltip
                key={s.session}
                className="block min-w-0"
                content={
                  <>
                    <div className="mb-1 font-semibold">{s.session}</div>
                    {s.cwd && <div className="text-muted">{s.cwd}</div>}
                    <div className="mt-1 leading-6">
                      oficial {fmt.compact(s.official.input + s.official.output)} · índice {fmt.compact(s.indexed.input + s.indexed.output)}
                    </div>
                    <div className="leading-6">
                      {fmt.int(s.requests)} requisições · {s.complete ? "cost-state cobre tudo" : "cost-state parcial"} · atribuição por {s.via}
                    </div>
                    {s.models.length > 0 && (
                      <div className="mt-1 text-2xs text-muted">
                        modelos: {s.models.map((m) => fmt.model(m.model)).join(", ")}
                      </div>
                    )}
                  </>
                }
              >
                <div className="flex min-w-0 items-baseline justify-between gap-2 border-b border-line-faint px-1 py-1 text-xs last:border-0 hover:bg-row-hover">
                  <span className="ellipsis font-mono">{s.cwd ? fmt.base(s.cwd) : s.session.slice(0, 8)}</span>
                  <span className="tabular shrink-0" style={{ color: Math.abs(s.diff_ratio) > 0.1 ? "var(--warn-text)" : undefined }}>
                    {s.diff_new_tokens >= 0 ? "+" : ""}
                    {fmt.compact(s.diff_new_tokens)} ({fmt.ratio(s.diff_ratio)})
                  </span>
                </div>
              </Tooltip>
            ))}
          </div>
        </div>
      )}
    </motion.div>
  );
}
