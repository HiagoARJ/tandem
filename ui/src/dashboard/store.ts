/**
 * Estado global de métricas — o `Hub` de `ui-leptos/src/dashboard/api.rs` em zustand.
 *
 * Por que global e não estado da página: a **barra de status**, os cartões da tela inicial e a
 * página de Contas mostram limites com a aba "Consumo" fechada, e a indexação acontece em segundo
 * plano desde o início do app. Então os limites, a situação do índice e o andamento da indexação
 * vivem aqui, e quem quiser só assina.
 *
 * ===== LIGAÇÃO COM O BACKEND: NO BOOT, NÃO NA PRIMEIRA TELA =====
 * O hub liga **na importação deste módulo** (última linha do arquivo). `iniciarMetricsHub()` é
 * idempotente (guarda de módulo), então quem chamar de novo — o `App.tsx`, uma página — não
 * duplica ouvinte nenhum, nem no StrictMode do React 19, que monta tudo duas vezes.
 *
 * **Por que não "quando algum componente monta" (era assim antes, e era um bug):** a primeira
 * versão ligava no efeito do `<MiniLimitsLive>` e no da página de Consumo. Só que a barra de
 * status só montava o `<MiniLimitsLive>` quando esta store JÁ tinha dado da conta — e a store só
 * teria dado depois de ligar. Ovo e galinha: sem abrir o Consumo o hub nunca ligava, a barra caía
 * no cache do CLI (`AccountView.limits`) e, quando o CLI apagou o `cachedUsageUtilization` do
 * `.claude.json`, mostrou "sem dados de limite" — com o backend tendo a medição ao vivo o tempo
 * todo. Lição: **o cache do CLI não é rede de segurança.** Em modo headless ele nem é gravado
 * (a conta Trabalho nunca teve), e quando é, pode sumir. A fonte da verdade dos limites é esta store,
 * e ela precisa estar viva desde o primeiro quadro.
 *
 * ===== O QUE AS OUTRAS TELAS CONSOMEM =====
 * - [`useAccountLimits`] — os limites ricos de uma conta (projeção, origem por janela, idade);
 * - [`useEffectiveLimits`] — o mesmo dado no formato `Limits` de `lib/types`, com o cache do CLI
 *   só como reserva: troca de uma linha para quem já usa `<MiniLimits>` e `<LimitRow>`.
 *
 * Eventos ouvidos:
 * - `metrics-updated` — fim de uma indexação: incrementa `dataTick` (quem depende de tokens
 *   recarrega) e relê limites e situação;
 * - `limits-updated` — limites de uma conta mudaram (é o que cada `rate-limit` do chat gera):
 *   incrementa `limitsTick` e relê limites;
 * - `metrics-progress` — andamento da indexação: alimenta a barra de progresso de verdade;
 * - `config-changed` — conta criada/removida: relê limites;
 * - `notification-clicked` — foca a aba do chat, ou abre "Consumo" se o alerta era de limite.
 *
 * Dois relógios, como no Leptos: `now` a cada 30 s (contagem para o reset e "há X min" não
 * podem congelar) e uma releitura dos limites a cada 60 s (o ritmo e a idade do dado mudam com
 * o tempo, e o CLI regrava o cache sem avisar).
 */

import { useMemo } from "react";
import { create } from "zustand";
import { events, isTauri, listen, type Unlisten } from "../lib/tauri";
import type { Limits } from "../lib/types";
import { useApp } from "../stores/app";
import { metrics, metricsEvents } from "./api";
import { ZERO_STATUS, type AccountLimits, type IndexStatus, type LimitsUpdated, type MetricsProgress, type NotificationClick } from "./types";

interface MetricsState {
  /** Limites efetivos de todas as contas, na ordem da configuração. */
  limits: AccountLimits[];
  /** Já voltou a primeira leitura? (Antes disso a tela mostra esqueleto, não "sem dados".) */
  loaded: boolean;
  status: IndexStatus;
  /** Andamento vivo da indexação, por conta (o evento é mais frequente que o `status`). */
  progress: MetricsProgress | null;
  /** Incrementa a cada `metrics-updated`: quem mostra tokens recarrega. */
  dataTick: number;
  /** Incrementa a cada `limits-updated`. */
  limitsTick: number;
  /** "Agora" em ms, atualizado a cada 30 s. */
  now: number;

  reloadLimits: () => Promise<void>;
  reloadStatus: () => Promise<void>;
  limitsOf: (account: string) => AccountLimits | undefined;
}

export const useMetrics = create<MetricsState>((set, get) => ({
  limits: [],
  loaded: false,
  status: ZERO_STATUS,
  progress: null,
  dataTick: 0,
  limitsTick: 0,
  now: Date.now(),

  reloadLimits: async () => {
    try {
      set({ limits: await metrics.limits(), loaded: true });
    } catch {
      // Falha ao ler limites não é erro de usuário (o banco pode estar sendo escrito agora);
      // a tela continua com o último valor bom e tenta de novo no próximo ciclo.
      set({ loaded: true });
    }
  },

  reloadStatus: async () => {
    try {
      const s = await metrics.status();
      // Parou de indexar: o andamento não serve mais e some junto com a barra.
      set({ status: s, progress: s.indexing ? get().progress : null });
    } catch {
      /* idem */
    }
  },

  limitsOf: (account) => get().limits.find((l) => l.account === account),
}));

/* =============================================================================================
   O que as outras telas consomem
   ============================================================================================= */

/**
 * Limites ricos de uma conta: janelas com projeção, `source` (`cache` | `live`) por janela,
 * `stale` e `age_min`.
 *
 * Devolve `undefined` enquanto o módulo de métricas não respondeu **e** quando a conta não tem
 * dado nenhum (`has_data = false`) — assim quem usa testa só `if (l)`, sem precisar conhecer o
 * campo `has_data`.
 *
 * O seletor devolve o próprio objeto da lista, que só muda de identidade quando a lista é relida:
 * o componente não re-renderiza a cada tique do relógio.
 */
export function useAccountLimits(accountId: string): AccountLimits | undefined {
  const l = useMetrics((s) => s.limits.find((x) => x.account === accountId));
  return l?.has_data ? l : undefined;
}

/**
 * Converte os limites ricos no formato `Limits` de `lib/types` (o mesmo de `AccountView.limits`),
 * que é o que `<MiniLimits>` e `<LimitRow>` já sabem desenhar.
 *
 * `fetched_ms` recebe `updated_ms` — a medição MAIS RECENTE entre as janelas (cache ou ao vivo) —
 * e não o `fetched_ms` do cache do CLI. É o que faz o "atualizado há X min" da dica dizer a idade
 * real do número na tela; com o `fetched_ms` do cache, um número ao vivo de agora apareceria como
 * "atualizado há 6 h", ou "-" quando o cache não existe.
 */
export function toCliLimits(l: AccountLimits): Limits {
  return {
    account: l.account,
    fetched_ms: l.updated_ms || l.fetched_ms,
    other_identity: l.other_identity,
    windows: l.windows.map((w) => ({
      kind: w.kind,
      label: w.label,
      percent: w.percent,
      resets_at: w.resets_at,
      severity: w.severity,
      hours: w.hours,
    })),
    extra: l.extra,
    breakdown: l.breakdown,
  };
}

/**
 * Limites de uma conta no formato `Limits`, vindos da **medição do módulo de métricas** (cache do
 * CLI + snapshots ao vivo), com o cache do CLI só como reserva enquanto a primeira leitura não
 * volta.
 *
 * É a troca de uma linha para as telas que já usam `<MiniLimits limits={a.limits} />` ou leem
 * `a.limits` direto:
 *
 *     const limites = useEffectiveLimits(a.id, a.limits);
 *     <MiniLimits limits={limites} />
 *
 * **Por que a reserva ainda existe**, se o cache não é confiável: nos primeiros milissegundos do
 * boot `metrics_limits` ainda não voltou, e o `AccountView.limits` já chegou junto com
 * `list_accounts`. Sem a reserva a tela piscaria "sem dados" por um quadro. Mas assim que o módulo
 * de métricas responde ele ganha sempre — inclusive quando diz que há dado e o cache sumiu, que
 * era exatamente o caso do bug.
 */
export function useEffectiveLimits(accountId: string, cacheDoCli: Limits | null | undefined): Limits | null {
  const rico = useAccountLimits(accountId);
  return useMemo(() => (rico ? toCliLimits(rico) : (cacheDoCli ?? null)), [rico, cacheDoCli]);
}

/* =============================================================================================
   Ligação com o backend (uma vez por processo)
   ============================================================================================= */

let iniciado = false;
let desligar: (() => void) | null = null;

/**
 * Registra ouvintes e relógios. Idempotente: pode ser chamada por quantos quiserem.
 *
 * Não desliga nada ao desmontar **de propósito** — o estado é do app, não da tela.
 * `pararMetricsHub` existe para o teste e para o recarregamento a quente do Vite.
 */
export function iniciarMetricsHub(): void {
  if (iniciado) return;
  iniciado = true;

  const st = useMetrics.getState();
  void st.reloadLimits();
  void st.reloadStatus();

  const pendentes: Promise<Unlisten>[] = [
    listen(metricsEvents.UPDATED, () => {
      useMetrics.setState((s) => ({ dataTick: s.dataTick + 1 }));
      void useMetrics.getState().reloadLimits();
      void useMetrics.getState().reloadStatus();
    }),
    listen<LimitsUpdated>(metricsEvents.LIMITS, () => {
      useMetrics.setState((s) => ({ limitsTick: s.limitsTick + 1 }));
      void useMetrics.getState().reloadLimits();
    }),
    listen<MetricsProgress>(metricsEvents.PROGRESS, (p) => {
      // O evento é a fonte mais fresca do andamento; o `status` só confirma no fim. Marcar
      // `indexing` aqui faz a barra aparecer na hora, sem esperar o próximo `metrics_status`.
      useMetrics.setState((s) => ({
        progress: p,
        status: { ...s.status, indexing: true, account: p.account, files_done: p.files_done, files_total: p.files_total, bytes_read: p.bytes_read },
      }));
    }),
    listen(events.CONFIG_CHANGED, () => void useMetrics.getState().reloadLimits()),
    listen<NotificationClick>(metricsEvents.NOTIFICATION_CLICKED, (p) => {
      // Aba de chat ainda aberta? Vai para ela. Alerta de limite: abre "Consumo".
      const app = useApp.getState();
      const id = typeof p.tab_id === "number" ? p.tab_id : typeof p.tab_id === "string" ? Number.parseInt(p.tab_id, 10) : NaN;
      if (Number.isFinite(id) && app.tabs.some((t) => t.id === id)) app.setActive(id);
      else if (p.kind === "limits") app.open({ kind: "usage" });
    }),
  ];

  const tNow = setInterval(() => useMetrics.setState({ now: Date.now() }), 30_000);
  const tLimits = setInterval(() => void useMetrics.getState().reloadLimits(), 60_000);

  desligar = () => {
    clearInterval(tNow);
    clearInterval(tLimits);
    pendentes.forEach((p) => void p.then((un) => un()).catch(() => undefined));
  };
}

/** Só para teste e para o recarregamento a quente do Vite. */
export function pararMetricsHub(): void {
  desligar?.();
  desligar = null;
  iniciado = false;
}

/** O Vite troca o módulo em desenvolvimento: sem isto os ouvintes acumulariam a cada salvamento. */
if (import.meta.hot) {
  import.meta.hot.dispose(() => pararMetricsHub());
}

// Liga no boot. Fora do Tauri (o layout aberto em `localhost` no navegador) não há backend: os
// comandos só rejeitariam e os relógios girariam à toa, então não liga.
if (isTauri) iniciarMetricsHub();
