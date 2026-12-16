/**
 * Comandos `metrics_*` e os nomes dos eventos do módulo de métricas.
 *
 * Porte de `ui-leptos/src/dashboard/api.rs`. Usa só o `invoke`/`listen` genéricos de
 * `src/lib/tauri.ts`, então **nenhum arquivo compartilhado precisou mudar** por causa daqui (o
 * agente do chat fez o mesmo em `src/chat/api.ts`).
 *
 * Lembretes do contrato do backend: argumentos em `snake_case`, erro chega como string
 * (o `invoke` de `lib/tauri.ts` já normaliza em `Error`).
 */

import { invoke } from "../lib/tauri";
import type {
  AccountLimits,
  Diagnosis,
  ExportFormat,
  ExportTable,
  Facets,
  Granularity,
  IndexStatus,
  PlanResult,
  Prefs,
  Report,
  ReportFilter,
  SnapPoint,
  CompareRow,
} from "./types";

/** Eventos emitidos pelo módulo de métricas (`src-tauri/src/commands/metrics.rs`). */
export const metricsEvents = {
  /** Fim de uma indexação. Payload: `MetricsUpdated`. */
  UPDATED: "metrics-updated",
  /** Limites de uma conta mudaram (cache do CLI ou `rate_limit_event`). Payload: `LimitsUpdated`. */
  LIMITS: "limits-updated",
  /** Andamento da indexação. Payload: `MetricsProgress`. */
  PROGRESS: "metrics-progress",
  /** Clique numa notificação do Windows. Payload: `NotificationClick`. */
  NOTIFICATION_CLICKED: "notification-clicked",
} as const;

/** Filtro vazio (o backend trata `null` como "sem filtro"). */
export function emptyFilter(): ReportFilter {
  return { accounts: null, project: null, session: null, model: null, period: "7d", from: null, to: null, declared_only: false };
}

export const metrics = {
  report: (filter: ReportFilter, granularity: Granularity) => invoke<Report>("metrics_report", { filter, granularity }),

  limits: () => invoke<AccountLimits[]>("metrics_limits"),

  limitHistory: (accounts: string[] | null, period: string, from: number | null, to: number | null) =>
    invoke<SnapPoint[]>("metrics_limit_history", { accounts, period, from, to }),

  compare: (accounts: string[] | null, period: string, from: number | null, to: number | null) =>
    invoke<CompareRow[]>("metrics_compare", { accounts, period, from, to }),

  facets: (accounts: string[] | null) => invoke<Facets>("metrics_facets", { accounts }),

  /** Grava a tabela escolhida. `path` vazio = `~/Downloads/tandem-<tabela>-<data>.<ext>`. */
  export: (filter: ReportFilter, granularity: Granularity, table: ExportTable, format: ExportFormat, path: string | null) =>
    invoke<string>("metrics_export", { filter, granularity, table, format, path }),

  getPrefs: () => invoke<Prefs>("metrics_get_prefs"),

  setPrefs: (p: { notify_limits?: boolean; notify_done?: boolean; notify_permission?: boolean }) =>
    invoke<Prefs>("metrics_set_prefs", {
      notify_limits: p.notify_limits ?? null,
      notify_done: p.notify_done ?? null,
      notify_permission: p.notify_permission ?? null,
    }),

  setThresholds: (thresholds: number[]) => invoke<Prefs>("metrics_set_thresholds", { thresholds }),

  /** `full: true` apaga o índice antes de reindexar (quando a atribuição muda de lógica). */
  reindex: (full = false) => invoke<void>("metrics_reindex", { full }),

  status: () => invoke<IndexStatus>("metrics_status"),

  testNotification: () => invoke<void>("metrics_test_notification"),

  /** Confere o índice contra o `cost-state` oficial que o CLI grava em cada conversa. */
  diagnose: (tolerance?: number, worst?: number) =>
    invoke<Diagnosis>("metrics_diagnose", { tolerance: tolerance ?? null, worst: worst ?? null }),

  /**
   * Reconciliação plano × tokens. Com `project`, responde "este projeto consumiu ~X% da sua
   * semana", com margem. É o comando que o painel coloca em destaque.
   */
  plan: (account: string, kind: string, project: string | null, period: string | null) =>
    invoke<PlanResult>("metrics_plan", { account, kind, project: project || null, period: period || null }),
};
