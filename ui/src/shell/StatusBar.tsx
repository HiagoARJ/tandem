/**
 * Barra de status: conta da aba ativa (ou a padrão) com as mini-barras de limite, as outras
 * contas em versão compacta, o estado do `claude.exe`, quantas abas de chat estão abertas e o
 * tema em vigor.
 *
 * Porte de `ui-leptos/src/status_bar.rs`, com uma diferença deliberada: os limites vêm do
 * `AccountView.limits` (o cache do CLI, que já chega em `list_accounts`), e não do `Hub` de
 * métricas. O `Hub` tem projeção e dado ao vivo, mas pertence ao painel de consumo, que outro
 * agente vai portar.
 *
 * **Contrato para o agente do painel:** quando o `Hub` existir em React, troque
 * `<AccountLimits>` abaixo pela versão rica (projeção + aviso de estouro + idade do dado). O
 * resto da barra não precisa mudar.
 */

import { AnimatePresence, motion } from "motion/react";
import { CircleCheck, CircleX, Loader2, Palette } from "lucide-react";
import type { CSSProperties } from "react";
import { cn } from "../lib/cn";
import { textSwap } from "../lib/motion";
import { useApp } from "../stores/app";
import { useTheme, useThemeDef } from "../stores/theme";
import { identityLabel, limitWindow, type AccountView } from "../lib/types";
import { pct } from "../lib/format";
import { Dot, GlowDot } from "../components/Badge";
import { MiniLimits } from "../components/Meter";
import { Tooltip } from "../components/Tooltip";

/** Resumo de limite de uma conta que não é a ativa: "5h 42% · sem 11%". */
function compact(a: AccountView): string {
  const f = limitWindow(a.limits, "five_hour")?.percent;
  const w = limitWindow(a.limits, "seven_day")?.percent;
  if (f != null && w != null) return `5h ${pct(f)} · sem ${pct(w)}`;
  if (f != null) return `5h ${pct(f)}`;
  if (w != null) return `sem ${pct(w)}`;
  return "—";
}

export function StatusBar() {
  const accounts = useApp((s) => s.accounts);
  const config = useApp((s) => s.config);
  const tabs = useApp((s) => s.tabs);
  const busy = useApp((s) => s.busy);
  const activeAccount = useApp((s) => s.activeAccount());
  const open = useApp((s) => s.open);
  const tema = useThemeDef();
  const fx = useTheme((s) => s.fx);
  const backdrop = useTheme((s) => s.backdrop);

  const atualId = activeAccount ?? config?.default_account ?? null;
  const atual = accounts.find((a) => a.id === atualId);
  const outras = accounts.filter((a) => a.id !== atual?.id);
  const chats = tabs.filter((t) => t.kind.kind === "chat").length;
  const gerando = busy.size;

  return (
    <footer
      className="glass-chrome relative z-20 flex h-[var(--h-statusbar)] shrink-0 items-center gap-3.5 overflow-hidden border-t border-line px-3 text-xs whitespace-nowrap"
      style={{ borderBottomLeftRadius: "var(--r-window)", borderBottomRightRadius: "var(--r-window)" }}
    >
      {/* Conta em foco. O acento dela vale para este trecho. */}
      {atual && (
        <span className="flex min-w-0 items-center gap-2" style={{ "--acc": atual.color } as CSSProperties}>
          <GlowDot color={atual.color} />
          <strong className="font-semibold text-fg">{atual.name}</strong>
          <span className="ellipsis max-w-[220px] text-muted">{identityLabel(atual)}</span>
        </span>
      )}
      {atual && (
        <button type="button" className="cursor-pointer" title="Clique para abrir Consumo" onClick={() => open({ kind: "usage" })}>
          <MiniLimits limits={atual.limits} />
        </button>
      )}

      {/* Estado da sessão: quantas abas estão gerando agora. */}
      <AnimatePresence>
        {gerando > 0 && (
          <motion.span
            initial={{ opacity: 0, y: 4 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: 4 }}
            transition={textSwap}
            className="flex items-center gap-1.5 text-accent-text"
          >
            <Loader2 size={12} className="animate-spin" />
            {gerando === 1 ? "gerando resposta…" : `${gerando} respostas em andamento`}
          </motion.span>
        )}
      </AnimatePresence>

      <span className="flex-1" />

      {/* Outras contas, compactas. */}
      {outras.map((a) => (
        <Tooltip key={a.id} content={`${a.name} · ${identityLabel(a)}\nClique para abrir Consumo`}>
          <button type="button" onClick={() => open({ kind: "usage" })} className="flex cursor-pointer items-center gap-1.5">
            <Dot color={a.color} size={8} />
            <span className="text-fg-2">{a.name}</span>
            <span className="tabular text-muted">{compact(a)}</span>
          </button>
        </Tooltip>
      ))}

      {chats > 0 && <span className="text-muted">{`${chats} aba(s) de chat`}</span>}

      {/* `claude.exe`: é a informação mais importante da barra quando falta. */}
      {config &&
        (config.claude_exe ? (
          <Tooltip content={config.claude_exe}>
            <span className="flex items-center gap-1 text-muted">
              <CircleCheck size={12} className="text-ok-text" />
              claude
            </span>
          </Tooltip>
        ) : (
          <Tooltip content={config.claude_exe_error ?? "O Claude Code não foi encontrado"}>
            <span className="flex items-center gap-1 text-danger-text">
              <CircleX size={12} />
              claude.exe não encontrado
            </span>
          </Tooltip>
        ))}

      {/* Tema em vigor: atalho de leitura (quem troca é o seletor da barra de título). */}
      <Tooltip content={`Tema ${tema.name} · efeitos ${fx === "full" ? "completos" : fx === "subtle" ? "sutis" : "desligados"} · janela ${backdrop === "none" ? "sem vidro" : backdrop}`}>
        <span className={cn("flex items-center gap-1 text-muted")}>
          <Palette size={12} />
          {tema.name}
        </span>
      </Tooltip>
    </footer>
  );
}
