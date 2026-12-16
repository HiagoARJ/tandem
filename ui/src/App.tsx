/**
 * Casca do app: barra de título (com as abas) | painel de git + área de visão + barra de conversas |
 * barra de status, mais as alças de redimensionar da janela sem moldura. O git fica à ESQUERDA e as
 * conversas à DIREITA; embaixo da área de visão abre o painel de execução de scripts.
 *
 * Aqui também ficam as ligações com o backend que valem para o app inteiro: carga inicial,
 * eventos (`sessions-changed`, `config-changed`, `account-login-finished`) e o relógio que relê
 * as contas de minuto em minuto (os limites mudam com o uso, o CLI regrava o cache).
 *
 * A visão de cada aba fica **montada** enquanto a aba existe, só escondida quando não é a ativa
 * (`hidden`). Isso é de propósito: o chat tem rolagem e estado de streaming, e desmontar perderia
 * os dois. A troca de aba é animada só na opacidade da camada, não na remontagem.
 */

import { AnimatePresence, MotionConfig, motion } from "motion/react";
import { useEffect } from "react";
import { Toaster } from "sonner";
import { TitleBar } from "./shell/TitleBar";
import { Sidebar } from "./shell/Sidebar";
import { SourceControl } from "./git/SourceControl";
import { RunDock } from "./git/RunDock";
import { useGit } from "./git/store";
import { iniciarTerminais, useTerminal } from "./terminal/store";
import { StatusBar } from "./shell/StatusBar";
import { ThemeScene } from "./shell/ThemeScene";
import { SetupBanner } from "./shell/SetupBanner";
import { ResizeHandles } from "./shell/WindowFrame";
import { WelcomePage } from "./pages/WelcomePage";
import { AccountsPage } from "./pages/AccountsPage";
import { UsagePage } from "./pages/UsagePage";
import { ChatPage } from "./pages/ChatPage";
import { SubagentPage } from "./pages/SubagentPage";
import { AgentsPage } from "./agents/AgentsPage";
import { EnvPage } from "./git/Env";
import { FilePage } from "./viewer/FilePage";
import { useApp } from "./stores/app";
import { useTheme } from "./stores/theme";
import { useUi } from "./stores/ui";
import { iniciarMetricsHub } from "./dashboard/store";
import { api, events, isTauri, listen } from "./lib/tauri";
import type { LoginFinished, SessionsChanged, Tab } from "./lib/types";
import { toast } from "sonner";
import { viewSwap, viewVariants } from "./lib/motion";

/** Visão de uma aba. */
function TabView({ tab }: { tab: Tab }) {
  switch (tab.kind.kind) {
    case "chat":
      return (
        <ChatPage tab={tab.id} account={tab.kind.target.account} project={tab.kind.target.project} session={tab.kind.target.session} />
      );
    case "usage":
      return <UsagePage />;
    case "accounts":
      return <AccountsPage />;
    case "subagent":
      return <SubagentPage path={tab.kind.ref.path} label={tab.kind.ref.label} />;
    case "agents":
      return <AgentsPage target={tab.kind.target} chatTab={tab.kind.chatTab} />;
    case "env":
      return <EnvPage repo={tab.kind.repo} path={tab.kind.path} />;
    case "file":
      return <FilePage path={tab.kind.path} />;
  }
}

export default function App() {
  const tabs = useApp((s) => s.tabs);
  const active = useApp((s) => s.active);
  const reloadAccounts = useApp((s) => s.reloadAccounts);
  const reloadTree = useApp((s) => s.reloadTree);
  const motionMode = useTheme((s) => s.motion);
  const syncFromBackend = useTheme((s) => s.syncFromBackend);

  // Carga inicial + aviso quando aberto fora do app.
  useEffect(() => {
    void reloadAccounts();
    void reloadTree();
    void syncFromBackend();
    // Limites: a barra de status, a tela inicial e a página de Contas leem do módulo de métricas.
    // O próprio `dashboard/store.ts` já liga o hub ao ser importado; esta chamada é a redundância
    // explícita (idempotente) para o boot nunca depender de a página de Consumo abrir — era esse
    // o bug do "sem dados de limite" quando o CLI apagava o cache.
    iniciarMetricsHub();
    // Antes de qualquer terminal abrir: a primeira saída de um shell chega logo que ele sobe.
    iniciarTerminais();
    if (!isTauri) {
      toast.error("Abra pelo app (cargo tauri dev): fora do Tauri os comandos não funcionam.", { duration: 10_000 });
    }
  }, [reloadAccounts, reloadTree, syncFromBackend]);

  // Eventos do backend. Um `useEffect` só, com cancelamento de todos no cleanup — sem isso o
  // StrictMode (que monta duas vezes em desenvolvimento) deixaria ouvintes duplicados.
  useEffect(() => {
    const subs = [
      listen<SessionsChanged>(events.SESSIONS_CHANGED, () => void reloadTree()),
      listen<null>(events.CONFIG_CHANGED, () => {
        void reloadAccounts();
        void reloadTree();
      }),
      listen<LoginFinished>(events.LOGIN_FINISHED, (p) => {
        if (p.ok) toast.success(`Login da conta '${p.id}' concluído.`);
        else toast.error(`Login da conta '${p.id}' falhou`, { description: p.error ?? "" });
        void reloadAccounts();
      }),
    ];
    return () => {
      subs.forEach((p) => void p.then((un) => un()).catch(() => undefined));
    };
  }, [reloadAccounts, reloadTree]);

  // Atalhos globais de abas e de leiaute. Ficam aqui (e não na faixa de abas) porque têm de
  // funcionar com o foco em qualquer lugar — no composer do chat, principalmente.
  //   Ctrl+W fecha a aba · Ctrl+Tab / Ctrl+Shift+Tab (ou Ctrl+PgDn/PgUp) trocam · Ctrl+1..8 vão
  //   à aba N, Ctrl+9 à última · Ctrl+T abre conversa nova no projeto da aba · Ctrl+B recolhe a
  //   barra de conversas · Ctrl+Shift+G recolhe o painel de git · Ctrl+J abre/recolhe o painel de
  //   baixo (com ele vazio, abre um terminal). Com um diálogo aberto nada disso vale (fecharia a aba por baixo dele).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (!e.ctrlKey || e.altKey || e.metaKey || e.defaultPrevented) return;
      if (document.querySelector('[role="dialog"][aria-modal="true"]')) return;
      // No terminal, Ctrl+W, Ctrl+B, Ctrl+T... são do shell (apagar palavra, voltar um caractere).
      // Só o Ctrl+J sai de lá, para recolher o painel.
      if ((e.target as Element | null)?.closest?.("[data-terminal]") && e.key.toLowerCase() !== "j") return;
      const app = useApp.getState();
      const { tabs, active } = app;
      const i = tabs.findIndex((t) => t.id === active);
      const ir = (n: number) => {
        const t = tabs[(n + tabs.length) % tabs.length];
        if (t) app.setActive(t.id);
      };
      const k = e.key.toLowerCase();
      if (k === "w" && !e.shiftKey) {
        if (active != null) app.close(active);
      } else if (e.key === "Tab" || e.key === "PageDown" || e.key === "PageUp") {
        if (!tabs.length) return;
        ir(i + (e.shiftKey || e.key === "PageUp" ? -1 : 1));
      } else if (/^[1-9]$/.test(e.key) && !e.shiftKey) {
        if (!tabs.length) return;
        ir(e.key === "9" ? tabs.length - 1 : Math.min(Number(e.key) - 1, tabs.length - 1));
      } else if (k === "t" && !e.shiftKey) {
        app.newChat();
      } else if (k === "b" && !e.shiftKey) {
        useUi.getState().toggleSidebar();
      } else if (k === "g" && e.shiftKey) {
        useUi.getState().toggleScm();
      } else if (k === "j" && !e.shiftKey) {
        const g = useGit.getState();
        // Painel vazio: Ctrl+J abre um terminal, como num editor.
        if (g.runs.length === 0 && useTerminal.getState().terms.length === 0) void useTerminal.getState().open();
        else g.setDockOpen(!g.dockOpen);
      } else {
        return;
      }
      e.preventDefault();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  // Limites mudam com o uso: relê as contas a cada minuto.
  useEffect(() => {
    const t = setInterval(() => void reloadAccounts(), 60_000);
    return () => clearInterval(t);
  }, [reloadAccounts]);

  // Links do markdown abrem no navegador padrão, não dentro do WebView.
  useEffect(() => {
    const onClick = (e: MouseEvent) => {
      const a = (e.target as Element | null)?.closest?.("a[href]") as HTMLAnchorElement | null;
      if (!a) return;
      const href = a.getAttribute("href") ?? "";
      if (/^(https?:|mailto:)/.test(href)) {
        e.preventDefault();
        void api.openUrl(href).catch((err) => toast.error(String(err)));
      } else if (href === "#") {
        e.preventDefault();
      }
    };
    window.addEventListener("click", onClick);
    return () => window.removeEventListener("click", onClick);
  }, []);

  return (
    // `reducedMotion` ligado ao nível de efeitos E ao `prefers-reduced-motion` do Windows: com
    // "reduced", o Framer aplica o estado final sem animar.
    <MotionConfig reducedMotion={motionMode === "reduced" ? "always" : "never"}>
      <div className="flex h-full flex-col overflow-hidden" style={{ borderRadius: "var(--r-window)" }}>
        <TitleBar />
        <div className="flex min-h-0 flex-1">
          <SourceControl />
          {/* `min-h-0` é obrigatório: num filho de flex o `min-height` padrão é `auto`, então o
              `<main>` cresceria além da janela e o `overflow-y-auto` da página nunca rolaria.
              É o bug clássico de flexbox — ele apareceu na tela de Contas. */}
          <main className="relative flex min-h-0 min-w-0 flex-1 flex-col">
            <SetupBanner />
            <div className="relative min-h-0 flex-1">
              {/* Tela inicial só quando não há aba nenhuma. */}
              <AnimatePresence>
                {tabs.length === 0 && (
                  <motion.div
                    key="welcome"
                    className="absolute inset-0 overflow-auto"
                    variants={viewVariants}
                    initial="initial"
                    animate="animate"
                    exit="exit"
                    transition={viewSwap}
                  >
                    <WelcomePage />
                  </motion.div>
                )}
              </AnimatePresence>
              {/* Cada aba fica montada; a inativa é só escondida.
                  `overflow-clip` e não `overflow-hidden`: o `hidden` ainda é rolável por código
                  (`scrollIntoView`, foco), e um filho que vaze desloca a visão inteira sem deixar
                  barra de rolagem para voltar. Com `clip` o painel não rola de jeito nenhum. */}
              {tabs.map((t) => (
                <div
                  key={t.id}
                  role="tabpanel"
                  aria-hidden={active !== t.id}
                  className="absolute inset-0 flex flex-col overflow-clip"
                  style={{ display: active === t.id ? "flex" : "none" }}
                >
                  <TabView tab={t} />
                </div>
              ))}
            </div>
            <RunDock />
          </main>
          <Sidebar />
        </div>
        <StatusBar />
      </div>
      {/* Cena animada do tema (Constelação e os 25 da coleção), atrás da interface. */}
      <ThemeScene />
      <ResizeHandles />
      <Toaster
        // No alto, abaixo da barra de título: embaixo à direita o aviso cobria o botão de enviar
        // do chat e a barra de status — justo o que se olha depois de uma ação.
        position="top-center"
        offset={{ top: 50 }}
        closeButton
        richColors={false}
        // O toast pega as cores do tema em vigor, inclusive na troca de tema (são variáveis CSS).
        toastOptions={{
          style: {
            background: "var(--glass-4)",
            backdropFilter: "var(--glass-filter-4)",
            WebkitBackdropFilter: "var(--glass-filter-4)",
            border: "1px solid var(--line-strong)",
            color: "var(--text-1)",
            borderRadius: "var(--r-lg)",
            boxShadow: "var(--e-4)",
            fontFamily: "var(--font-sans)",
            fontSize: "var(--fs-200)",
          },
          // A descrição do sonner vem num cinza fixo que some no vidro claro; aqui é o `--text-2`.
          classNames: { description: "!text-fg-2" },
        }}
      />
    </MotionConfig>
  );
}
