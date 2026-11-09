/**
 * Estado global de métricas — o `Hub` de `ui-leptos/src/dashboard/api.rs` em zustand.
 *
 * Por que global e não estado da página: a **barra de status** mostra limites mesmo com a aba
 * "Consumo" fechada, e a indexação acontece em segundo plano desde o início do app. Então os
 * limites, a situação do índice e o andamento da indexação vivem aqui, e quem quiser só assina.
 *
 * ===== LIGAÇÃO COM O BACKEND =====
 * Os ouvintes são registrados **uma vez** (`iniciar()`, com guarda de módulo) na primeira vez
 * que algum componente monta. Isso evita editar `App.tsx` (que é compartilhado) e sobrevive ao
 * StrictMode do React 19, que monta tudo duas vezes em desenvolvimento.
 *
 * Eventos ouvidos:
 * - `metrics-updated` — fim de uma indexação: incrementa `dataTick` (quem depende de tokens
 *   recarrega) e relê limites e situação;
 * - `limits-updated` — limites de uma conta mudaram: incrementa `limitsTick` e relê limites;
 * - `metrics-progress` — andamento da indexação: alimenta a barra de progresso de verdade;
 * - `config-changed` — conta criada/removida: relê limites;
 * - `notification-clicked` — foca a aba do chat, ou abre "Consumo" se o alerta era de limite.
 *
 * Dois relógios, como no Leptos: `now` a cada 30 s (contagem para o reset e "há X min" não
 * podem congelar) e uma releitura dos limites a cada 60 s (o ritmo e a idade do dado mudam com
 * o tempo, e o CLI regrava o cache sem avisar).
 */

import { create } from "zustand";
import { events, listen, type Unlisten } from "../lib/tauri";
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
   Ligação com o backend (uma vez por processo)
   ============================================================================================= */

let iniciado = false;
let desligar: (() => void) | null = null;

/**
 * Registra ouvintes e relógios. Idempotente: pode ser chamada por quantos componentes quiser.
 *
 * Não desliga nada ao desmontar **de propósito** — o estado é do app, não da tela, e a barra de
 * status fica montada enquanto a janela existe. `pararMetricsHub` existe para o teste.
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
