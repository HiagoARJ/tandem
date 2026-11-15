/**
 * Barra de título própria: marca, abas de conversa, seletor de tema e botões de janela.
 *
 * Detalhes que não são óbvios:
 * - `data-tauri-drag-region="deep"` no `<header>`: o `drag.js` do Tauri sobe a árvore a partir do
 *   alvo e para no primeiro elemento clicável, então botões, abas e campos continuam recebendo o
 *   clique, e o resto da barra arrasta a janela. A ABA é um elemento clicável (tem `tabindex`), e
 *   por isso chama `windowApi.startDragging()` à mão — só depois de o ponteiro andar uns pixels
 *   com o botão apertado, para não roubar o clique simples.
 * - A aba ativa é um `layoutId`: a placa de vidro **desliza** de uma aba para a outra.
 * - A aba que está gerando mostra a bolinha da conta pulsando. Quem liga isso é o chat, por
 *   `useApp.getState().setBusy(tabId, true/false)` (ver `stores/app.ts`).
 * - A faixa de abas rola na horizontal e esconde a barra de rolagem: com 12 conversas abertas, a
 *   barra de rolagem na barra de título fica horrível.
 */

import { AnimatePresence, motion } from "motion/react";
import { Bot, Network, PanelLeftClose, PanelLeftOpen, PanelRightClose, PanelRightOpen, PieChart, Plus, Users, X, FileKey2 } from "lucide-react";
import { useEffect, useRef, type CSSProperties } from "react";
import { cn } from "../lib/cn";
import { slide, stagger, tapIcon } from "../lib/motion";
import { tabLabel, useApp } from "../stores/app";
import type { Tab, TabKind } from "../lib/types";
import { Dot } from "../components/Badge";
import { IconButton } from "../components/Button";
import { baseName } from "../lib/format";
import { useUi } from "../stores/ui";
import { useShallow } from "zustand/react/shallow";
import { Tooltip } from "../components/Tooltip";
import { ThemePicker } from "./ThemePicker";
import { WindowControls } from "./WindowFrame";
import { windowApi } from "../lib/tauri";

/** Ícone por tipo de aba. Conversa não tem ícone: tem a bolinha da conta, que informa mais. */
function tabIcon(kind: TabKind) {
  switch (kind.kind) {
    case "usage":
      return PieChart;
    case "accounts":
      return Users;
    case "subagent":
      return Bot;
    case "agents":
      return Network;
    case "env":
      return FileKey2;
    default:
      return null;
  }
}

function TabButton({ tab, index }: { tab: Tab; index: number }) {
  const active = useApp((s) => s.active === tab.id);
  const busy = useApp((s) => s.busy.has(tab.id));
  const colorOf = useApp((s) => s.colorOf);
  const setActive = useApp((s) => s.setActive);
  const close = useApp((s) => s.close);
  const { title, color } = tabLabel(tab.kind, colorOf);
  const Icon = tabIcon(tab.kind);
  const ref = useRef<HTMLDivElement>(null);
  // A aba que fica ativa (Ctrl+Tab, clique na barra lateral) rola para a vista na faixa.
  useEffect(() => {
    if (active) ref.current?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [active]);

  return (
    <motion.div
      ref={ref}
      layout="position"
      initial={{ opacity: 0, y: -6, scale: 0.96 }}
      animate={{ opacity: 1, y: 0, scale: 1 }}
      exit={{ opacity: 0, scale: 0.94, transition: { duration: 0.12 } }}
      transition={{ ...slide, delay: stagger(index, 0.02, 0.1) }}
      role="tab"
      aria-selected={active}
      // Tabindex itinerante: só a aba ativa é parada de Tab; as setas andam entre as abas
      // (padrão ARIA de abas). Antes cada aba eram DUAS paradas (a aba e o X).
      tabIndex={active ? 0 : -1}
      data-tab-id={tab.id}
      title={`${title}
Ctrl+W fecha · Ctrl+Tab troca`}
      style={color ? ({ "--acc": color } as CSSProperties) : undefined}
      className={cn(
        // Encolhe como aba de navegador (até 120 px, onde o título ainda se lê) antes de a faixa precisar rolar.
        "group relative flex h-8 max-w-[240px] min-w-[120px] flex-[0_1_auto] cursor-pointer items-center gap-2 rounded-md px-2.5 text-sm transition-colors",
        active ? "text-fg" : "text-muted hover:bg-row-hover hover:text-fg-2",
      )}
      onClick={() => setActive(tab.id)}
      onKeyDown={(e) => {
        if (e.key === "Enter" || e.key === " ") {
          e.preventDefault();
          setActive(tab.id);
          return;
        }
        // Delete fecha a aba focada (Ctrl+W e o clique do meio também; Ctrl+W é global, App.tsx).
        if (e.key === "Delete") {
          e.preventDefault();
          close(tab.id);
          setTimeout(() => focusActiveTab(), 0);
          return;
        }
        const { tabs } = useApp.getState();
        const i = tabs.findIndex((t) => t.id === tab.id);
        const destino =
          e.key === "ArrowRight" ? tabs[(i + 1) % tabs.length] : e.key === "ArrowLeft" ? tabs[(i - 1 + tabs.length) % tabs.length] : e.key === "Home" ? tabs[0] : e.key === "End" ? tabs[tabs.length - 1] : null;
        if (destino) {
          e.preventDefault();
          setActive(destino.id);
          setTimeout(() => focusActiveTab(), 0);
        }
      }}
      onAuxClick={(e) => {
        if (e.button === 1) close(tab.id);
      }}
      // Arrastar a janela a partir de uma aba: só quando o ponteiro de fato se mexe com o botão
      // apertado, para não roubar o clique simples.
      onPointerDown={(e) => {
        if (e.button !== 0) return;
        const alvo = e.currentTarget;
        const x0 = e.clientX;
        const y0 = e.clientY;
        const mover = (m: PointerEvent) => {
          if (Math.abs(m.clientX - x0) + Math.abs(m.clientY - y0) > 6) {
            limpar();
            void windowApi.startDragging();
          }
        };
        const limpar = () => {
          alvo.removeEventListener("pointermove", mover as EventListener);
          window.removeEventListener("pointerup", limpar);
        };
        alvo.addEventListener("pointermove", mover as EventListener);
        window.addEventListener("pointerup", limpar);
      }}
    >
      {/* Placa de vidro da aba ativa: um elemento só, que viaja entre as abas. */}
      {active && <motion.span layoutId="tab-active" transition={slide} className="glass-2 absolute inset-0 rounded-md" />}
      {/* Risco na cor da conta, embaixo da aba ativa. */}
      {active && color && <motion.span layoutId="tab-accent" transition={slide} className="absolute bottom-0 left-2.5 right-2.5 h-[2px] rounded-full bg-acc" />}
      <span className="relative flex min-w-0 items-center gap-2">
        {color && <Dot color={color} pulse={busy} size={8} title={busy ? "gerando resposta…" : undefined} />}
        {Icon && <Icon size={13} className="shrink-0" />}
        <span className="ellipsis">{title}</span>
      </span>
      <motion.button
        type="button"
        // Fora da ordem de Tab: pelo teclado, Delete na aba (ou Ctrl+W) fecha.
        tabIndex={-1}
        aria-label={`Fechar ${title}`}
        whileTap={tapIcon}
        onClick={(e) => {
          e.stopPropagation();
          close(tab.id);
        }}
        className={cn(
          "relative flex h-5 w-5 shrink-0 items-center justify-center rounded-xs text-muted transition-opacity hover:bg-row-press hover:text-fg",
          // O X só aparece na aba ativa ou no hover: com 10 abas, 10 X's viram ruído.
          active ? "opacity-70" : "opacity-0 group-hover:opacity-70",
        )}
      >
        <X size={12} />
      </motion.button>
    </motion.div>
  );
}

/** Foca a aba ativa na faixa (depois de trocar pelas setas, ou de fechar com Delete). */
function focusActiveTab() {
  const id = useApp.getState().active;
  if (id != null) document.querySelector<HTMLElement>(`[role=tab][data-tab-id="${id}"]`)?.focus();
}

export function TitleBar() {
  const tabs = useApp((s) => s.tabs);
  const newChat = useApp((s) => s.newChat);
  // `useShallow`: o seletor monta um objeto novo a cada chamada; sem isso o zustand re-renderiza em laço.
  const alvo = useApp(useShallow((s) => s.newChatTarget()));
  const hidden = useUi((s) => s.sidebarHidden);
  const toggleSidebar = useUi((s) => s.toggleSidebar);
  const scmHidden = useUi((s) => s.scmHidden);
  const toggleScm = useUi((s) => s.toggleScm);

  return (
    // `data-tauri-drag-region="deep"`: arrasta ao clicar em QUALQUER lugar da barra, menos nos
    // elementos clicáveis. O `drag.js` do Tauri sobe a árvore a partir do alvo e para num
    // elemento clicável (BUTTON, INPUT, `role` interativo ou `tabindex` >= 0), então as abas e os
    // botões de janela continuam recebendo o clique. Com o atributo "bare" (sem valor) só o
    // clique DIRETO no <header> arrastaria, e clicar no espaço vazio da faixa de abas não
    // funcionaria — foi o que a verificação pegou.
    <header
      data-tauri-drag-region="deep"
      className="glass-chrome relative z-30 flex h-[var(--h-titlebar)] shrink-0 items-center gap-1 border-b border-line pl-3"
      style={{ borderTopLeftRadius: "var(--r-window)", borderTopRightRadius: "var(--r-window)" }}
    >
      <Tooltip content={scmHidden ? "Mostrar o painel de git (Ctrl+Shift+G)" : "Recolher o painel de git (Ctrl+Shift+G)"} side="bottom">
        <IconButton
          icon={scmHidden ? PanelLeftOpen : PanelLeftClose}
          label={scmHidden ? "Mostrar o painel de git" : "Recolher o painel de git"}
          aria-expanded={!scmHidden}
          size={28}
          onClick={toggleScm}
          className="-ml-1"
        />
      </Tooltip>
      {/* Marca. `pointer-events-none` para o clique cair no <header> e virar arraste. */}
      <div className="pointer-events-none flex shrink-0 items-center gap-2 pr-2">
        <span
          aria-hidden
          className="h-[18px] w-[18px] rounded-xs"
          style={{ background: "linear-gradient(135deg, var(--accent-text), var(--accent-2-text) 55%, var(--accent-3-text))", boxShadow: "0 4px 14px -6px var(--accent-text)" }}
        />
        <span className="text-base font-semibold tracking-[0.2px] text-fg">Relay</span>
      </div>

      {/* Faixa de abas. Rola na horizontal, sem barra de rolagem visível. Só as ABAS rolam: o "+"
          e o espaço de arrastar ficam fora, senão com muitas abas o "+" sumia rolado para fora. */}
      <div
        role="tablist"
        aria-label="Abas abertas (←/→ trocam, Delete fecha)"
        className="flex min-w-0 shrink items-center gap-0.5 overflow-x-auto overflow-y-hidden [scrollbar-width:none] [&::-webkit-scrollbar]:hidden"
      >
        <AnimatePresence initial={false} mode="popLayout">
          {tabs.map((t, i) => (
            <TabButton key={t.id} tab={t} index={i} />
          ))}
        </AnimatePresence>
      </div>
      {/* "Nova conversa" no projeto da aba ativa (ou no mais recente). Antes este botão abria a
          página de Contas, o que ninguém esperava de um "+". Sem projeto nenhum ainda, o caminho
          é "Abrir pasta" na barra lateral, e o botão some. */}
      {tabs.length > 0 && alvo && (
        <Tooltip content={`Nova conversa em ${baseName(alvo.project)} (Ctrl+T)`}>
          <motion.button
            type="button"
            aria-label={`Nova conversa em ${baseName(alvo.project)}`}
            whileTap={tapIcon}
            onClick={() => newChat()}
            className="ml-0.5 flex h-7 w-7 shrink-0 items-center justify-center rounded-md text-muted transition-colors hover:bg-row-hover hover:text-fg"
          >
            <Plus size={14} />
          </motion.button>
        </Tooltip>
      )}
      {/* Espaço vazio para arrastar a janela. `self-stretch` em vez de `h-full`: o pai é
          `items-center`, e com `h-full` este div ficava com 0px de altura (sem área para arrastar). */}
      <div className="min-w-10 flex-1 self-stretch" />

      <div className="flex shrink-0 items-center gap-0.5 pl-1">
        <ThemePicker />
        {/* As conversas ficam à direita, então o botão que as recolhe também. */}
        <Tooltip content={hidden ? "Mostrar as conversas (Ctrl+B)" : "Recolher as conversas (Ctrl+B)"} side="bottom">
          <IconButton
            icon={hidden ? PanelRightOpen : PanelRightClose}
            label={hidden ? "Mostrar as conversas" : "Recolher as conversas"}
            aria-expanded={!hidden}
            size={28}
            onClick={toggleSidebar}
          />
        </Tooltip>
      </div>
      <WindowControls />
    </header>
  );
}
