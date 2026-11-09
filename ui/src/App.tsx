/**
 * Casca do app: barra de título (com as abas) | barra lateral + área de visão | barra de status,
 * mais as alças de redimensionar da janela sem moldura.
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
import { StatusBar } from "./shell/StatusBar";
import { SetupBanner } from "./shell/SetupBanner";
import { ResizeHandles } from "./shell/WindowFrame";
import { WelcomePage } from "./pages/WelcomePage";
import { AccountsPage } from "./pages/AccountsPage";
import { UsagePage } from "./pages/UsagePage";
import { ChatPage } from "./pages/ChatPage";
import { SubagentPage } from "./pages/SubagentPage";
import { useApp } from "./stores/app";
import { useTheme } from "./stores/theme";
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
          <Sidebar />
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
              {/* Cada aba fica montada; a inativa é só escondida. */}
              {tabs.map((t) => (
                <div
                  key={t.id}
                  role="tabpanel"
                  aria-hidden={active !== t.id}
                  className="absolute inset-0 flex flex-col overflow-hidden"
                  style={{ display: active === t.id ? "flex" : "none" }}
                >
                  <TabView tab={t} />
                </div>
              ))}
            </div>
          </main>
        </div>
        <StatusBar />
      </div>
      <ResizeHandles />
      <Toaster
        position="bottom-right"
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
        }}
      />
    </MotionConfig>
  );
}
