/**
 * Tipos do JSON dos comandos `metrics_*` (`src-tauri/src/commands/metrics.rs` e
 * `crates/tandem-core/src/metrics/**`).
 *
 * Ficam aqui, e não em `src/lib/types.ts`, por dois motivos: o painel é o único consumidor, e
 * assim a leva 2 não precisa editar um arquivo compartilhado (o agente do chat fez o mesmo com
 * `src/chat/types.ts`). O espelho é MANUAL, como o de `lib/types.ts` — a justificativa está lá.
 *
 * ===== O QUE MUDOU NA REESCRITA DA CONTAGEM (leia antes de mexer) =====
 *
 * O número principal **não é mais o total**. `Report.primary_metric` vale `"new_tokens"`, e
 * tokens novos = entrada + saída + escrita de cache. Motivo, nos dados reais do usuário: 7 dias
 * deram **39,8 M de tokens novos contra 1,54 B de leitura de cache**. O total antigo era 39x
 * maior e não dizia nada sobre o que pesa no plano. Leitura de cache continua visível, mas
 * SECUNDÁRIA — e em `Sum` os dois números já vêm prontos (`new_tokens` e `processed`).
 *
 * Os números agora também carregam PROCEDÊNCIA e CONFIANÇA, e a tela precisa mostrar isso:
 * - `Report.attribution` — quanto veio do dono declarado na transcrição e quanto é palpite pela
 *   pasta (`declared_ratio < 1` => parte do número é estimativa);
 * - `Report.cost` — custo oficial do CLI contra estimado pela tabela de preços, com a origem;
 * - `Report.by_identity` — quem de fato rodou (e-mail e organização);
 * - `Block.anchored` / `Block.source` — bloco de 5h ancorado no reset real ou reconstruído;
 * - `WindowView.source` — `cache` (cache do CLI) ou `live` (`rate_limit_event`).
 *
 * Convenções do backend (valem para tudo aqui): campos em `snake_case`, todo struct de saída tem
 * `#[serde(default)]` e erro de comando chega como string.
 */

/* =============================================================================================
   Tokens e somas
   ============================================================================================= */

export interface Tokens {
  input: number;
  output: number;
  /** Parte de `output` gasta em thinking (não soma por fora). */
  thinking: number;
  cache_write_5m: number;
  cache_write_1h: number;
  cache_read: number;
}

/**
 * Soma de um grupo de chamadas.
 *
 * `new_tokens` e `processed` são calculados no Rust (`Sum::add`) e vêm prontos; as funções
 * abaixo existem para recalcular a partir de um `Tokens` solto (camadas do gráfico, por ex.).
 */
export interface Sum {
  tokens: Tokens;
  requests: number;
  /** Custo equivalente em API pela tabela de preços (estimativa). */
  cost_usd: number;
  /** **Tokens novos**: entrada + saída + escrita de cache. É o número principal. */
  new_tokens: number;
  /** Tudo que a API processou, inclusive leitura de cache. */
  processed: number;
}

export const ZERO_TOKENS: Tokens = {
  input: 0,
  output: 0,
  thinking: 0,
  cache_write_5m: 0,
  cache_write_1h: 0,
  cache_read: 0,
};

export const ZERO_SUM: Sum = { tokens: ZERO_TOKENS, requests: 0, cost_usd: 0, new_tokens: 0, processed: 0 };

export function cacheWrite(t: Tokens): number {
  return t.cache_write_5m + t.cache_write_1h;
}

/** Entrada + saída + escrita de cache. Espelha `Tokens::new_tokens` do Rust. */
export function newTokens(t: Tokens): number {
  return t.input + t.output + cacheWrite(t);
}

/** Tudo que a API processou. Espelha `Tokens::processed`. */
export function processed(t: Tokens): number {
  return newTokens(t) + t.cache_read;
}

export function cacheHitRatio(t: Tokens): number {
  const d = t.input + t.cache_read + cacheWrite(t);
  return d === 0 ? 0 : t.cache_read / d;
}

/**
 * Tokens novos de uma `Sum`, preferindo o campo que o Rust calculou.
 *
 * O fallback existe porque `#[serde(default)]` deixaria `new_tokens` em 0 se um dia o campo
 * sumisse do JSON — e aí o painel inteiro mostraria zero sem dizer por quê.
 */
export function sumNew(s: Sum): number {
  return s.new_tokens || newTokens(s.tokens);
}

export function sumProcessed(s: Sum): number {
  return s.processed || processed(s.tokens);
}

/* =============================================================================================
   Camadas do gráfico empilhado
   ---------------------------------------------------------------------------------------------
   Ordem FIXA. As quatro primeiras são tokens NOVOS (o que pesa); a última é leitura de cache,
   que fica fora da pilha principal por padrão — ela é ~39x maior e achataria todo o resto.
   ============================================================================================= */

export interface TokenLayer {
  key: string;
  label: string;
  /** Índice da paleta categórica (`--cat-N`). */
  cat: number;
  /** A camada conta como token novo? */
  isNew: boolean;
  of: (t: Tokens) => number;
}

export const TOKEN_LAYERS: TokenLayer[] = [
  { key: "input", label: "Entrada", cat: 1, isNew: true, of: (t) => t.input },
  // "Saída" exclui o thinking, que vira camada própria: somar os dois contaria em dobro.
  { key: "output", label: "Saída", cat: 2, isNew: true, of: (t) => Math.max(0, t.output - t.thinking) },
  { key: "thinking", label: "Thinking", cat: 3, isNew: true, of: (t) => Math.min(t.thinking, t.output) },
  { key: "cw5m", label: "Cache write 5m", cat: 4, isNew: true, of: (t) => t.cache_write_5m },
  { key: "cw1h", label: "Cache write 1h", cat: 5, isNew: true, of: (t) => t.cache_write_1h },
  { key: "cread", label: "Leitura de cache", cat: 6, isNew: false, of: (t) => t.cache_read },
];

/** Quantas camadas são de tokens novos (as primeiras da lista). */
export const NEW_LAYERS = TOKEN_LAYERS.filter((l) => l.isNew).length;

/** Cor de uma camada, para `fill`/`background` em SVG e em selo. */
export function catColor(n: number): string {
  // 1..8; acima disso dá a volta, para nunca sair sem cor.
  return `var(--cat-${((n - 1) % 8) + 1})`;
}

/* =============================================================================================
   Relatório (`metrics_report`)
   ============================================================================================= */

export type Granularity = "hour" | "day" | "week" | "month";

export interface Bucket {
  label: string;
  /** Início do bucket (unix segundos). */
  start: number;
  sum: Sum;
}

/** Médias. **Todas em tokens novos**, não em processados. */
export interface Averages {
  per_active_hour: number;
  per_elapsed_hour: number;
  per_active_day: number;
  per_calendar_day: number;
  per_week: number;
  per_request: number;
  per_session: number;
  active_hours: number;
  active_days: number;
}

export interface Peaks {
  /** `["2026-11-08 14:00", tokens]`. */
  hour: [string, number] | null;
  day: [string, number] | null;
  /** `[sessionId, tokens]`. */
  session: [string, number] | null;
}

/** Origem da janela de 5h de um bloco. */
export type BlockSource = "snapshot" | "hit" | "estimado" | (string & {});

export interface Block {
  account: string;
  /** Unix segundos. */
  start: number;
  end: number;
  first: number;
  last: number;
  sum: Sum;
  active: boolean;
  /** Tokens novos por minuto entre o primeiro e o último evento. */
  burn_per_min: number;
  /** Tokens novos previstos no fim do bloco, no ritmo atual (só bloco ativo). */
  projected_total: number | null;
  /**
   * `true` = o fim do bloco é o `resets_at` que a API informou (janela REAL).
   * `false` = a janela foi reconstruída pelos horários dos eventos (ESTIMATIVA).
   */
  anchored: boolean;
  /** `snapshot` e `hit` são âncoras reais; `estimado` é reconstrução. */
  source: BlockSource;
}

/** De onde o bloco tirou a âncora, em português. */
export function blockSourceLabel(b: Block): string {
  if (!b.anchored) return "janela reconstruída pelos horários (estimativa)";
  if (b.source === "hit") return "ancorado no aviso de limite da transcrição";
  if (b.source === "snapshot") return "ancorado no reset informado pela API";
  return `ancorado (${b.source})`;
}

/**
 * Qualidade da atribuição: quanto do número é declarado pela transcrição e quanto é palpite
 * pela pasta. `declared_ratio < 1` => diga na tela que parte é estimativa.
 */
export interface AttributionView {
  declared_requests: number;
  guessed_requests: number;
  declared_new_tokens: number;
  guessed_new_tokens: number;
  /** Fração 0–1 dos tokens novos com dono declarado. 1 = nada é palpite. */
  declared_ratio: number;
  /** Soma por via: `owner`, `org`, `folder`. */
  by_via: [string, Sum][];
}

/** Como o dono do evento foi decidido, em português. */
export function viaLabel(via: string): string {
  switch (via) {
    case "owner":
      return "dono declarado (conta)";
    case "org":
      return "dono declarado (organização)";
    case "lent":
      return "plano emprestado de outra conta";
    case "folder":
      return "palpite pela pasta (estimativa)";
    default:
      return via;
  }
}

/** Uma identidade do Claude (conta + organização) que apareceu no relatório. */
export interface IdentityRow {
  account_uuid: string;
  organization_uuid: string;
  /** E-mail e organização, quando a conta está configurada. */
  label: string;
  /** Conta do Tandem a que foi atribuída. */
  account: string;
  declared: boolean;
}

export type CostSource = "official" | "estimated" | "mixed";

export function costSourceLabel(s: CostSource): string {
  switch (s) {
    case "official":
      return "oficial (cost-state do CLI)";
    case "estimated":
      return "estimado (tabela de preços)";
    default:
      return "oficial + estimado";
  }
}

/**
 * Custo com a origem explícita. Conversa inteiramente dentro do intervalo usa o total oficial
 * que o próprio CLI gravou; o resto é estimado pela tabela de preços.
 */
export interface CostView {
  total_usd: number;
  official_usd: number;
  estimated_usd: number;
  sessions_official: number;
  sessions_estimated: number;
  source: CostSource;
}

/** Dados de uma conversa para abrir no chat. */
export interface SessionInfo {
  account: string;
  /** `.jsonl` principal (é o argumento de `load_transcript`). `null` = arquivo não existe mais. */
  path: string | null;
  cwd: string | null;
  title: string;
  updated: string | null;
}

export interface Report {
  total: Sum;
  web_search: number;
  web_fetch: number;
  sessions: number;
  cache_hit_ratio: number;
  /** Unix segundos. */
  first_ts: number | null;
  last_ts: number | null;
  series: Bucket[];
  averages: Averages;
  peaks: Peaks;
  blocks: Block[];
  by_account: [string, Sum][];
  by_model: [string, Sum][];
  by_project: [string, Sum][];
  by_session: [string, Sum][];
  /** Soma por identidade do Claude que realmente rodou. */
  by_identity: [IdentityRow, Sum][];
  tools: [string, number][];
  /** `[dia da semana 0=seg][hora]` -> tokens novos. */
  heatmap: number[][];
  attribution: AttributionView;
  cost: CostView;
  /** Qual número os rankings e as médias usam. Hoje sempre `new_tokens`. */
  primary_metric: string;

  // ---- extras que só o comando acrescenta (`ReportOut`) ----
  /** Intervalo efetivo (unix segundos). `null` em "tudo". */
  from: number | null;
  to: number;
  granularity: Granularity;
  sessions_info: Record<string, SessionInfo>;
  /** Tamanho real das listas antes do corte (`sessions`, `projects`, `blocks`, `tools`). */
  counts: Record<string, number>;
  generated_ms: number;
}

/** Filtro enviado ao backend. String vazia vale como "sem filtro". */
export interface ReportFilter {
  accounts: string[] | null;
  project: string | null;
  session: string | null;
  model: string | null;
  /** `24h` | `7d` | `30d` | `90d` | `all` | `custom`. */
  period: string | null;
  /** Unix segundos (só com `period = "custom"`). */
  from: number | null;
  to: number | null;
  /** Só eventos com dono declarado na transcrição (descarta palpite pela pasta). */
  declared_only: boolean;
}

/* =============================================================================================
   Limites (`metrics_limits`, `metrics_limit_history`)
   ============================================================================================= */

export interface Window {
  /** `five_hour` | `seven_day` | `seven_day_opus` | ... */
  kind: string;
  label: string;
  percent: number;
  /** RFC 3339. */
  resets_at: string | null;
  /** `normal` | `warning` | `critical`. */
  severity: string | null;
  /** Duração nominal da janela em horas (5 ou 168). */
  hours: number;
}

export interface Projection {
  /** %/hora desde o início da janela (supõe uso desde o começo). */
  avg_rate: number | null;
  /** %/hora entre os snapshots desta janela (mais fiel ao ritmo atual). */
  recent_rate: number | null;
  /** RFC 3339 de quando chega a 100% no ritmo usado. */
  hits_100_at: string | null;
  hits_before_reset: boolean;
  hours_to_reset: number | null;
  /** A janela já reiniciou depois da leitura: o % real agora é desconhecido (≈0). */
  expired: boolean;
}

/** `cache` = cache do CLI (`.claude.json`); `live` = `rate_limit_event` de uma conversa aberta. */
export type LimitSource = "cache" | "live";

export interface WindowView extends Window {
  /** "5h", "semanal", "semanal Opus"... */
  short: string;
  /** Quando este % foi medido (ms). */
  measured_ms: number;
  live: boolean;
  source: LimitSource;
  projection: Projection | null;
}

export interface Extra {
  enabled: boolean;
  used: number;
  limit: number;
  percent: number;
  currency: string;
  disabled_reason: string | null;
}

export interface AccountLimits {
  account: string;
  name: string;
  color: string;
  has_data: boolean;
  other_identity: boolean;
  /** `fetchedAtMs` do cache do CLI (0 = sem cache). */
  fetched_ms: number;
  /** Medição mais recente entre as janelas (cache ou ao vivo). */
  updated_ms: number;
  age_min: number | null;
  /** Dado com mais de 5 min. */
  stale: boolean;
  windows: WindowView[];
  extra: Extra | null;
  /** (superfície, %) da semana: Claude Code, Chats, Cowork... */
  breakdown: [string, number][];
}

/** Ponto do histórico de limites (gráfico do % ao longo do tempo). */
export interface SnapPoint {
  account: string;
  kind: string;
  /** ms desde 1970. */
  ms: number;
  percent: number;
  resets_at: string | null;
}

/* =============================================================================================
   Comparação, facetas, preferências, índice
   ============================================================================================= */

export interface CompareRow {
  /** Id da conta, ou `"total"`. */
  account: string;
  name: string;
  color: string;
  total: Sum;
  sessions: number;
  cache_hit_ratio: number;
  web_search: number;
  web_fetch: number;
  averages: Averages;
  peaks: Peaks;
  first_ts: number | null;
  last_ts: number | null;
  top_model: string | null;
  top_project: string | null;
}

export interface Facet {
  value: string;
  account: string | null;
  total: number;
}

export interface Facets {
  projects: Facet[];
  models: Facet[];
}

export interface Prefs {
  thresholds: number[];
  notify_limits: boolean;
  notify_done: boolean;
  notify_permission: boolean;
}

/** Situação da indexação (`metrics_status`) e também o que a barra de progresso lê. */
export interface IndexStatus {
  indexing: boolean;
  /** Fim da última indexação (ms; 0 = nunca). */
  last_run_ms: number;
  last_duration_ms: number;
  last_events: number;
  /** Total de eventos de uso no banco. */
  total_events: number;
  last_error: string | null;
  /** Conta sendo indexada agora (vazio quando parado). */
  account: string;
  files_done: number;
  files_total: number;
  bytes_read: number;
  /** Eventos sem dono declarado (uso estimado pela pasta), no banco. */
  guessed_events: number;
  /** Versão do esquema do índice (muda => reindexação completa automática). */
  index_version: number;
}

export const ZERO_STATUS: IndexStatus = {
  indexing: false,
  last_run_ms: 0,
  last_duration_ms: 0,
  last_events: 0,
  total_events: 0,
  last_error: null,
  account: "",
  files_done: 0,
  files_total: 0,
  bytes_read: 0,
  guessed_events: 0,
  index_version: 0,
};

/** Payload do evento `metrics-progress`. */
export interface MetricsProgress {
  account: string;
  files_done: number;
  files_total: number;
  bytes_read: number;
}

/** Payload do evento `metrics-updated`. */
export interface MetricsUpdated {
  accounts: string[];
  events: number;
  duration_ms: number;
}

/** Payload do evento `limits-updated`. */
export interface LimitsUpdated {
  account: string;
}

/** Payload de `notification-clicked`. */
export interface NotificationClick {
  kind: string | null;
  account: string | null;
  /** O chat manda número; a notificação pode devolver string. */
  tab_id: number | string | null;
}

/* =============================================================================================
   Reconciliação plano × tokens (`metrics_plan`) — a resposta que o usuário mais queria
   ---------------------------------------------------------------------------------------------
   O plano não é medido em tokens, então "este projeto comeu X% da minha semana" não tem resposta
   exata. O backend ESTIMA a taxa de conversão cruzando o quanto a janela andou (snapshots de
   `utilization` e janelas que bateram 100%) com os tokens do mesmo intervalo, por modelo, e
   resolve por mínimos quadrados não negativos. Vem com margem e nível de confiança — e quando
   não dá confiança, a resposta certa é dizer isso, não inventar número.
   ============================================================================================= */

export type Confidence = "none" | "low" | "medium" | "high";

export function confidenceLabel(c: Confidence): string {
  switch (c) {
    case "high":
      return "confiança alta";
    case "medium":
      return "confiança média";
    case "low":
      return "confiança baixa";
    default:
      return "sem confiança";
  }
}

/** Tom semântico de um nível de confiança (selo e cor do número). */
export function confidenceTone(c: Confidence): "ok" | "warn" | "danger" | "neutral" {
  switch (c) {
    case "high":
      return "ok";
    case "medium":
      return "warn";
    case "low":
      return "danger";
    default:
      return "neutral";
  }
}

/** Taxa estimada de um modelo: % da janela por milhão de tokens novos. */
export interface ModelRate {
  model: string;
  percent_per_mtok: number;
  /** Em quantos intervalos este modelo apareceu. */
  samples: number;
  /** Milhões de tokens novos deste modelo no conjunto usado para estimar. */
  mtok: number;
}

/** Um intervalo usado no ajuste. */
export interface PlanSample {
  /** Unix segundos. */
  from: number;
  to: number;
  /** Quanto a janela andou (pontos percentuais). */
  percent: number;
  /** `snapshots` (duas medições) ou `hit` (janela que bateu 100%). */
  from_source: string;
  new_tokens: number;
  /** Previsto pelo modelo ajustado (para ver o resíduo). */
  predicted: number;
}

export interface Reconciliation {
  account: string;
  kind: string;
  /** Horas da janela (5 ou 168). */
  window_hours: number;
  rates: ModelRate[];
  /** Taxa única (%/Mtok) ignorando a diferença entre modelos. */
  overall_percent_per_mtok: number | null;
  /** Faixa observada da taxa única — a margem honesta (nos dados reais varia até 3x). */
  overall_low: number | null;
  overall_high: number | null;
  samples: PlanSample[];
  r2: number;
  /** Qualidade do ajuste pelo erro relativo (1 = perfeito). Vale mais que o `r²` aqui. */
  fit_quality: number;
  /** Janelas descartadas por aparecerem em mais de uma conta. */
  ambiguous_windows: number;
  /** Erro médio absoluto, em pontos percentuais. */
  mean_abs_error: number;
  confidence: Confidence;
  /** Explicação em português do que foi (ou não) possível concluir. */
  note: string;
}

/** `metrics_plan` com `project`: quanto daquela janela o projeto consumiu. */
export interface ProjectShare {
  percent: number;
  /** Margem em pontos percentuais (nos dados do usuário deu ~36% ± 18). */
  margin: number;
  new_tokens: number;
}

export interface PlanResult {
  reconciliation: Reconciliation;
  project_share: ProjectShare | null;
}

/* =============================================================================================
   Diagnóstico (`metrics_diagnose`)
   ============================================================================================= */

export interface ModelDiff {
  model: string;
  official: Tokens;
  indexed: Tokens;
  diff_new_tokens: number;
}

export interface SessionCheck {
  session: string;
  account: string;
  cwd: string | null;
  via: string;
  official: Tokens;
  indexed: Tokens;
  official_usd: number;
  estimated_usd: number;
  diff_new_tokens: number;
  diff_ratio: number;
  cache_read_ratio: number;
  complete: boolean;
  requests: number;
  models: ModelDiff[];
  ok: boolean;
}

export interface Diagnosis {
  checked: number;
  without_official: number;
  complete: number;
  partial: number;
  ok: number;
  diverging: number;
  official_new_tokens: number;
  indexed_new_tokens: number;
  official_cache_read: number;
  indexed_cache_read: number;
  official_usd: number;
  estimated_usd: number;
  total_diff_ratio: number;
  cache_read_diff_ratio: number;
  note: string;
  worst: SessionCheck[];
}

/* =============================================================================================
   Exportação
   ============================================================================================= */

export type ExportTable = "series" | "projects" | "models" | "sessions" | "blocks" | "accounts" | "tools";
export type ExportFormat = "csv" | "json";

export const EXPORT_TABLES: { value: ExportTable; label: string }[] = [
  { value: "series", label: "Série (granularidade escolhida)" },
  { value: "projects", label: "Por projeto" },
  { value: "models", label: "Por modelo" },
  { value: "sessions", label: "Por conversa" },
  { value: "blocks", label: "Blocos de 5h" },
  { value: "accounts", label: "Por conta" },
  { value: "tools", label: "Ferramentas" },
];

/* =============================================================================================
   Ordem de exibição das janelas de limite
   ============================================================================================= */

/** Mesma ordem de `limits::KINDS` no Rust. */
const KIND_ORDER = ["five_hour", "seven_day", "seven_day_overage_included", "seven_day_opus", "seven_day_sonnet", "seven_day_oauth_apps", "seven_day_cowork"];

export function kindOrder(kind: string): number {
  const i = KIND_ORDER.indexOf(kind);
  return i < 0 ? KIND_ORDER.length : i;
}

/** Janela de um tipo, numa lista de `WindowView`. */
export function findWindow(l: AccountLimits | null | undefined, kind: string): WindowView | undefined {
  return l?.windows.find((w) => w.kind === kind);
}
