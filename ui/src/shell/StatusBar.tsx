/**
 * Barra de status: responde de relance a três perguntas — **qual conta**, **quanto de limite** e
 * **se algo está rodando**. Porte de `ui-leptos/src/status_bar.rs`, reorganizado na revisão de UX.
 *
 * O que saiu e por quê:
 * - o e-mail ao lado do nome ("Pessoal voce@exemplo.com") duplicava a identidade e era
 *   cortado no meio; foi para a dica. O nome da conta já identifica;
 * - "4 aba(s) de chat", "✓ claude" e o nome do tema: informação que não muda decisão nenhuma. O
 *   `claude.exe` só aparece quando FALTA (aí é a coisa mais importante da barra), e o tema está
 *   no seletor da barra de título.
 *
 * Largura: a barra é um contêiner (`@container`) e as outras contas encolhem por degrau — nome +
 * 5h + semanal na janela larga, só o pior percentual na média, e somem na estreita (a conta da
 * aba ativa fica sempre). Antes, em 900 px, "Cliente X —" era escrito por cima do "5h 78%".
 *
 * Limites: uma fonte só para a barra, a tela inicial e a página de Contas — o módulo de métricas
 * (`dashboard/store.ts`, do agente do Consumo), que junta o cache do CLI e a medição ao vivo. A
 * versão rica (`MiniLimitsLive`: origem, projeção, idade) quando há dado; senão `useEffectiveLimits`
 * cai no cache do CLI que veio em `list_accounts`.
 */

import { AnimatePresence, motion } from "motion/react";
import { CircleX, Loader2, Play, SquareTerminal, TriangleAlert, UserRoundX } from "lucide-react";
import { useGit } from "../git/store";
import { useTerminal } from "../terminal/store";
import type { CSSProperties } from "react";
import { cn } from "../lib/cn";
import { textSwap } from "../lib/motion";
import { tabLabel, useApp } from "../stores/app";
import { hasLogin, identityLabel, limitWindow, type AccountView } from "../lib/types";
import { levelColor, pct, resetIn } from "../lib/format";
import { Dot, GlowDot } from "../components/Badge";
import { MiniLimits } from "../components/Meter";
import { Tooltip } from "../components/Tooltip";
import { MiniLimitsLive, willOverflow } from "../dashboard/MiniLimitsLive";
import { useAccountLimits, useEffectiveLimits, useMetrics } from "../dashboard/store";

/** Uma conta que NÃO é a da aba ativa: bolinha, nome (se couber) e o percentual. */
function OtherAccount({ a }: { a: AccountView }) {
  const open = useApp((s) => s.open);
  const eff = useEffectiveLimits(a.id, a.limits);
  const rico = useAccountLimits(a.id);
  const agora = useMetrics((s) => s.now);
  const f = limitWindow(eff, "five_hour");
  const w = limitWindow(eff, "seven_day");
  const pior = Math.max(f?.percent ?? -1, w?.percent ?? -1);
  const logado = hasLogin(a);
  const estoura = willOverflow(rico, agora);

  const dica = [
    `${a.name} · ${identityLabel(a)}`,
    !logado ? "Sem login: use “Fazer login” na página Contas." : null,
    f ? `Sessão (5h): ${pct(f.percent)} · ${resetIn(f.resets_at)}` : null,
    w ? `Semanal: ${pct(w.percent)} · ${resetIn(w.resets_at)}` : null,
    logado && !f && !w ? "Limite ainda não medido: aparece depois da primeira conversa nesta conta." : null,
    estoura ? "No ritmo atual, estoura antes do reset." : null,
    "Clique para abrir Consumo",
  ]
    .filter(Boolean)
    .join("\n");

  return (
    <Tooltip content={dica}>
      <button
        type="button"
        onClick={() => open(logado ? { kind: "usage" } : { kind: "accounts" })}
        aria-label={dica.split("\n").join(". ")}
        className="flex cursor-pointer items-center gap-1.5 rounded-xs px-1 py-0.5 transition-colors hover:bg-row-hover"
      >
        <Dot color={a.color} size={8} />
        <span className="hidden text-fg-2 @min-[1180px]:inline">{a.name}</span>
        {!logado ? (
          <UserRoundX size={12} className="text-warn-text" aria-hidden />
        ) : pior >= 0 ? (
          <>
            {/* Larga: 5h e semanal. Média: só o pior dos dois, que é o que limita. */}
            <span className="tabular hidden text-muted @min-[1180px]:inline">
              {[f && `5h ${pct(f.percent)}`, w && `sem ${pct(w.percent)}`].filter(Boolean).join(" · ")}
            </span>
            <span className="tabular @min-[1180px]:hidden" style={{ color: pior >= 75 ? levelColor(pior) : "var(--text-3)" }}>
              {pct(pior)}
            </span>
          </>
        ) : null}
        {estoura && <TriangleAlert size={11} strokeWidth={2.5} className="text-danger-text" aria-hidden />}
      </button>
    </Tooltip>
  );
}

export function StatusBar() {
  const accounts = useApp((s) => s.accounts);
  const config = useApp((s) => s.config);
  const tabs = useApp((s) => s.tabs);
  const busy = useApp((s) => s.busy);
  const colorOf = useApp((s) => s.colorOf);
  const activeAccount = useApp((s) => s.activeAccount());
  const setActive = useApp((s) => s.setActive);

  const atualId = activeAccount ?? config?.default_account ?? null;
  const atual = accounts.find((a) => a.id === atualId);
  const outras = accounts.filter((a) => a.id !== atual?.id);
  const gerando = tabs.filter((t) => busy.has(t.id));
  const runs = useGit((s) => s.runs);
  const dockOpen = useGit((s) => s.dockOpen);
  const setDockOpen = useGit((s) => s.setDockOpen);
  const rodando = runs.filter((r) => r.running);
  const terminais = useTerminal((s) => s.terms.length);
  const vendoTerminal = useGit((s) => s.dockOpen && s.dockView === "term");

  return (
    <footer
      className="glass-chrome @container relative z-20 flex h-[var(--h-statusbar)] shrink-0 items-center gap-3 overflow-hidden border-t border-line px-2.5 text-xs whitespace-nowrap"
      style={{ borderBottomLeftRadius: "var(--r-window)", borderBottomRightRadius: "var(--r-window)" }}
    >
      {/* Conta em foco. O acento dela vale para este trecho. */}
      {atual && <ActiveAccount a={atual} isTabAccount={!!activeAccount} />}

      {/* Estado da sessão: quantas abas estão gerando agora. Clique vai para a (primeira) aba. */}
      <AnimatePresence>
        {gerando.length > 0 && (
          <motion.span initial={{ opacity: 0, y: 4 }} animate={{ opacity: 1, y: 0 }} exit={{ opacity: 0, y: 4 }} transition={textSwap} className="flex">
            <Tooltip content={gerando.map((t) => tabLabel(t.kind, colorOf).title).join("\n") + "\nClique para ir à aba"}>
              <button
                type="button"
                onClick={() => setActive(gerando[0]!.id)}
                className="flex cursor-pointer items-center gap-1.5 rounded-xs px-1 py-0.5 text-accent-text hover:bg-row-hover"
              >
                <Loader2 size={12} className="animate-spin" />
                {gerando.length === 1 ? "gerando resposta…" : `${gerando.length} respostas em andamento`}
              </button>
            </Tooltip>
          </motion.span>
        )}
      </AnimatePresence>

      {/* Scripts do package.json rodando (painel de git). Clique abre a saída. */}
      {rodando.length > 0 && (
        <Tooltip content={rodando.map((r) => `${r.package} · ${r.command}`).join("\n") + "\nClique para ver a saída (Ctrl+J)"}>
          <button
            type="button"
            onClick={() => (dockOpen && !vendoTerminal ? setDockOpen(false) : useGit.setState({ dockOpen: true, dockView: "run" }))}
            className="flex cursor-pointer items-center gap-1.5 rounded-xs px-1 py-0.5 text-ok-text hover:bg-row-hover">
            <Play size={11} fill="currentColor" />
            {rodando.length === 1 ? `${rodando[0]!.script} rodando` : `${rodando.length} scripts rodando`}
          </button>
        </Tooltip>
      )}

      {/* Terminal integrado (painel de baixo). Sem nenhum aberto, abre um. */}
      <Tooltip content={terminais ? "Mostrar ou recolher o terminal (Ctrl+J)" : "Abrir um terminal (Ctrl+J)"}>
        <button
          type="button"
          onClick={() => {
            const t = useTerminal.getState();
            if (t.terms.length === 0) void t.open();
            else if (vendoTerminal) setDockOpen(false);
            else t.setActive(t.active ?? t.terms[t.terms.length - 1]!.id);
          }}
          className={cn("flex cursor-pointer items-center gap-1.5 rounded-xs px-1 py-0.5 hover:bg-row-hover hover:text-fg", vendoTerminal ? "text-fg" : "text-muted")}
        >
          <SquareTerminal size={12} />
          Terminal{terminais > 1 && <span className="tabular text-muted">{terminais}</span>}
        </button>
      </Tooltip>

      <span className="min-w-0 flex-1" />

      {/* `claude.exe`: só quando falta — aí é a informação mais importante da barra. */}
      {config && !config.claude_exe && (
        <Tooltip content={config.claude_exe_error ?? "O Claude Code não foi encontrado"}>
          <span className="flex items-center gap-1 font-medium text-danger-text">
            <CircleX size={12} />
            claude.exe não encontrado
          </span>
        </Tooltip>
      )}

      {/* Outras contas, compactas. Somem na barra estreita (a da aba ativa fica). */}
      {outras.length > 0 && (
        <span className="hidden items-center gap-1 @min-[700px]:flex" aria-label="Outras contas">
          {outras.map((a) => (
            <OtherAccount key={a.id} a={a} />
          ))}
        </span>
      )}
    </footer>
  );
}

/** A conta da aba ativa (ou a padrão): nome + limites ricos. */
function ActiveAccount({ a, isTabAccount }: { a: AccountView; isTabAccount: boolean }) {
  const open = useApp((s) => s.open);
  const eff = useEffectiveLimits(a.id, a.limits);
  const logado = hasLogin(a);
  return (
    <span className="flex min-w-0 shrink-0 items-center gap-2.5" style={{ "--acc": a.color } as CSSProperties}>
      <Tooltip content={`${a.name} · ${identityLabel(a)}\n${isTabAccount ? "Conta da aba ativa" : "Conta padrão (nenhuma conversa em foco)"}\nClique para abrir Contas`}>
        <button
          type="button"
          onClick={() => open({ kind: "accounts" })}
          className="flex min-w-0 cursor-pointer items-center gap-1.5 rounded-xs px-1 py-0.5 hover:bg-row-hover"
        >
          <GlowDot color={a.color} />
          <strong className="ellipsis max-w-[160px] font-semibold text-fg">{a.name}</strong>
        </button>
      </Tooltip>
      {!logado ? (
        <button
          type="button"
          onClick={() => open({ kind: "accounts" })}
          className="flex cursor-pointer items-center gap-1 rounded-xs px-1 py-0.5 text-warn-text hover:bg-row-hover"
        >
          <UserRoundX size={12} />
          sem login
        </button>
      ) : (
        <button
          type="button"
          className={cn("flex cursor-pointer items-center rounded-xs px-1 py-0.5 hover:bg-row-hover")}
          aria-label="Limites da conta — abrir Consumo"
          onClick={() => open({ kind: "usage" })}
        >
          <MiniLimitsLive account={a.id} fallback={<MiniLimits limits={eff} />} />
        </button>
      )}
    </span>
  );
}
