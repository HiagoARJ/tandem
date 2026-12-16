/**
 * Painel de baixo: a saída dos scripts do `package.json` iniciados no painel de git e os
 * terminais integrados (`terminal/`), embaixo da área de conversa — como num editor.
 *
 * Uma aba por execução e uma por terminal. A saída de um script acompanha o fim enquanto o
 * usuário não rola para cima; se ele subir para ler um erro, a rolagem fica onde está até ele
 * voltar ao fim.
 *
 * Endereços `http://localhost:3000` na saída são links: o ouvinte de cliques do `App` abre no
 * navegador padrão.
 */

import { ChevronDown, Eraser, PanelBottomClose, Play, Plus, RotateCw, Square, SquareTerminal, Trash2, X } from "lucide-react";
import { useEffect, useLayoutEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { cn } from "../lib/cn";
import { baseName } from "../lib/format";
import { IconButton } from "../components/Button";
import { Menu } from "../components/Menu";
import { Tooltip } from "../components/Tooltip";
import { instanciaDe, useTerminal } from "../terminal/store";
import { TerminalPane } from "../terminal/TerminalPane";
import { parseAnsi, type Seg } from "./ansi";
import { useGit } from "./store";
import type { RunView } from "./types";

/** Bolinha de estado: verde rodando, vermelha erro, cinza terminou/parado. */
function estado(r: RunView): { cor: string; texto: string } {
  if (r.running) return { cor: "var(--ok-text)", texto: "rodando" };
  if (r.stopped) return { cor: "var(--text-3)", texto: "parado" };
  if (r.code === 0) return { cor: "var(--text-3)", texto: "terminou" };
  return { cor: "var(--danger-text)", texto: r.code == null ? "encerrado" : `saiu com código ${r.code}` };
}

function estiloDe(s: Seg): CSSProperties | undefined {
  if (!s.color && !s.bold && !s.dim && !s.italic && !s.underline) return undefined;
  return {
    color: s.color,
    fontWeight: s.bold ? 600 : undefined,
    opacity: s.dim ? 0.65 : undefined,
    fontStyle: s.italic ? "italic" : undefined,
    textDecoration: s.underline ? "underline" : undefined,
  };
}

function Saida({ run }: { run: RunView }) {
  const caixa = useRef<HTMLDivElement>(null);
  /** O usuário está no fim da saída? Só aí a rolagem acompanha o que chega. */
  const noFim = useRef(true);
  const linhas = useMemo(() => parseAnsi(run.output), [run.output]);

  useLayoutEffect(() => {
    const el = caixa.current;
    if (el && noFim.current) el.scrollTop = el.scrollHeight;
  }, [linhas]);

  // Trocar de aba volta ao fim da saída da aba nova.
  useEffect(() => {
    noFim.current = true;
    const el = caixa.current;
    if (el) el.scrollTop = el.scrollHeight;
  }, [run.id]);

  return (
    <div
      ref={caixa}
      onScroll={(e) => {
        const el = e.currentTarget;
        noFim.current = el.scrollHeight - el.scrollTop - el.clientHeight < 24;
      }}
      className="min-h-0 flex-1 overflow-auto px-3 py-2 font-mono text-xs leading-[1.5] text-fg-2 select-text"
    >
      <div className="text-muted">
        {`> ${run.command}`}
        <span className="ml-2 opacity-70">{run.cwd}</span>
      </div>
      {linhas.map((linha, i) => (
        <div key={i} className="min-h-[1.5em] whitespace-pre-wrap [overflow-wrap:anywhere]">
          {linha.map((s, j) =>
            s.href ? (
              <a key={j} href={s.href} style={estiloDe(s)} className="text-accent-text underline underline-offset-2">
                {s.text}
              </a>
            ) : (
              <span key={j} style={estiloDe(s)}>
                {s.text}
              </span>
            ),
          )}
        </div>
      ))}
      {!run.running && <div className="mt-1 text-muted">{`— ${estado(run).texto} —`}</div>}
    </div>
  );
}

/** Botão "+" (shell padrão) e a seta ao lado, que abre o menu para escolher o shell. */
function NovoTerminal() {
  const shells = useTerminal((s) => s.shells);
  const padrao = useTerminal((s) => s.shellPadrao);
  const { open, loadShells } = useTerminal.getState();
  const [aberto, setAberto] = useState(false);
  const seta = useRef<HTMLSpanElement>(null);
  const nomePadrao = (shells.find((s) => s.id === padrao) ?? shells[0])?.label ?? "shell padrão";

  useEffect(() => void loadShells(), [loadShells]);

  // Botão DIVIDIDO, numa peça só com borda: à esquerda abre o shell padrão, à direita a lista de
  // shells. Separados (um "+" e uma seta soltos), pareciam três controles iguais junto da seta
  // de recolher o painel. Botões simples, sem `title`: a dica é só a do `Tooltip`.
  return (
    <>
      <span ref={seta} className="flex h-6 shrink-0 items-stretch overflow-hidden rounded-md border border-line-strong">
        <Tooltip content={`Novo terminal (${nomePadrao})`} className="flex">
          <button
            type="button"
            aria-label={`Novo terminal (${nomePadrao})`}
            onClick={() => void open()}
            className="flex cursor-pointer items-center gap-1 px-1.5 text-xs text-fg-2 transition-colors hover:bg-row-hover hover:text-fg"
          >
            <SquareTerminal size={13} />
            <Plus size={11} />
          </button>
        </Tooltip>
        <span aria-hidden className="w-px bg-line-strong" />
        <Tooltip content="Escolher o shell: PowerShell, cmd, Git Bash…" className="flex">
          <button
            type="button"
            aria-label="Escolher o shell do terminal novo"
            aria-haspopup="menu"
            aria-expanded={aberto}
            onClick={() => setAberto(true)}
            className={cn("flex cursor-pointer items-center px-1 text-muted transition-colors hover:bg-row-hover hover:text-fg", aberto && "bg-row-active text-fg")}
          >
            <ChevronDown size={12} />
          </button>
        </Tooltip>
      </span>
      <Menu
        open={aberto}
        anchor={seta.current}
        onClose={() => setAberto(false)}
        label="Abrir terminal"
        width={230}
        items={
          shells.length
            ? shells.map((sh) => ({ label: sh.label, icon: SquareTerminal, hint: sh.id === padrao ? "padrão" : undefined, onSelect: () => void open(sh.id) }))
            : [{ label: "Nenhum shell encontrado", onSelect: () => undefined, disabled: true }]
        }
      />
    </>
  );
}

/** Uma aba da faixa do painel (execução ou terminal). */
function Aba({
  ativo,
  titulo,
  cor,
  pulsa = false,
  terminal = false,
  rotuloFechar,
  onSelect,
  onClose,
  children,
}: {
  ativo: boolean;
  titulo: string;
  cor: string;
  pulsa?: boolean;
  /** Ícone de terminal no lugar da bolinha. */
  terminal?: boolean;
  rotuloFechar: string;
  onSelect: () => void;
  onClose: () => void;
  children: ReactNode;
}) {
  return (
    <div
      role="tab"
      aria-selected={ativo}
      tabIndex={ativo ? 0 : -1}
      title={titulo}
      onClick={onSelect}
      onAuxClick={(ev) => ev.button === 1 && onClose()}
      onKeyDown={(ev) => (ev.key === "Enter" || ev.key === " ") && onSelect()}
      className={cn(
        "group flex h-6 max-w-[240px] shrink-0 cursor-pointer items-center gap-1.5 rounded-sm pr-1 pl-2 text-xs transition-colors",
        ativo ? "bg-row-active text-fg" : "text-muted hover:bg-row-hover hover:text-fg-2",
      )}
    >
      {terminal ? (
        <SquareTerminal size={12} aria-hidden className="shrink-0" style={{ color: cor }} />
      ) : (
        <span aria-hidden className={cn("h-[7px] w-[7px] shrink-0 rounded-full", pulsa && "animate-pulse")} style={{ background: cor }} />
      )}
      <span className="ellipsis">{children}</span>
      <button
        type="button"
        tabIndex={-1}
        aria-label={rotuloFechar}
        onClick={(ev) => {
          ev.stopPropagation();
          onClose();
        }}
        className={cn("flex h-4 w-4 shrink-0 items-center justify-center rounded-xs hover:bg-row-press hover:text-fg", ativo ? "opacity-70" : "opacity-0 group-hover:opacity-70")}
      >
        <X size={11} />
      </button>
    </div>
  );
}

export function RunDock() {
  const runs = useGit((s) => s.runs);
  const activeRun = useGit((s) => s.activeRun);
  const open = useGit((s) => s.dockOpen);
  const view = useGit((s) => s.dockView);
  const height = useGit((s) => s.dockHeight);
  const terms = useTerminal((s) => s.terms);
  const activeTerm = useTerminal((s) => s.active);
  const { setActiveRun, setDockOpen, setDockHeight, stopRun, removeRun, restartRun, clearRun } = useGit.getState();
  const { setActive: setActiveTerm, close: closeTerm } = useTerminal.getState();

  if (!open || (runs.length === 0 && terms.length === 0)) return null;
  const runAtual = runs.find((r) => r.id === activeRun) ?? runs[runs.length - 1];
  const termAtual = terms.find((t) => t.id === activeTerm) ?? terms[terms.length - 1];
  // Mostra o que foi pedido; se aquilo não existe mais, o que houver.
  const mostrarTerm = !!termAtual && (view === "term" || !runAtual);

  /** Arrastar a borda de cima muda a altura. */
  const arrastar = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    e.preventDefault();
    const [y0, h0] = [e.clientY, height];
    const mover = (m: PointerEvent) => setDockHeight(h0 + (y0 - m.clientY));
    const soltar = () => {
      window.removeEventListener("pointermove", mover);
      window.removeEventListener("pointerup", soltar);
    };
    window.addEventListener("pointermove", mover);
    window.addEventListener("pointerup", soltar);
  };

  return (
    <section aria-label="Execução e terminal" className="glass-chrome relative z-10 flex shrink-0 flex-col border-t border-line" style={{ height }}>
      <div onPointerDown={arrastar} className="absolute -top-[3px] right-0 left-0 z-10 h-[6px] cursor-ns-resize" aria-hidden />
      <div className="flex h-8 shrink-0 items-center gap-1 border-b border-line pr-1 pl-2">
        <div role="tablist" aria-label="Execuções e terminais" className="flex min-w-0 flex-1 items-center gap-0.5 overflow-x-auto [scrollbar-width:none] [&::-webkit-scrollbar]:hidden">
          {runs.map((r) => {
            const e = estado(r);
            return (
              <Aba
                key={`r${r.id}`}
                ativo={!mostrarTerm && r.id === runAtual?.id}
                titulo={`${r.command}\n${r.cwd}\n${e.texto}`}
                cor={e.cor}
                pulsa={r.running}
                rotuloFechar={`Fechar ${r.script}`}
                onSelect={() => setActiveRun(r.id)}
                onClose={() => void removeRun(r.id)}
              >
                {baseName(r.cwd)} <span className="text-muted">·</span> {r.script}
              </Aba>
            );
          })}
          {terms.map((t) => (
            <Aba
              key={`t${t.id}`}
              ativo={mostrarTerm && t.id === termAtual?.id}
              titulo={`${t.label}\n${t.cwd}${t.running ? "" : "\nencerrado"}`}
              cor={t.running ? "var(--accent-text)" : "var(--text-3)"}
              terminal
              rotuloFechar={`Fechar o terminal ${t.label}`}
              onSelect={() => setActiveTerm(t.id)}
              onClose={() => void closeTerm(t.id)}
            >
              {t.label} <span className="text-muted">·</span> {baseName(t.cwd)}
            </Aba>
          ))}
        </div>
        {!mostrarTerm && runAtual && (
          <>
            {runAtual.running ? (
              <Tooltip content="Parar (encerra o processo e os filhos)">
                <IconButton icon={Square} label="Parar" size={24} tone="danger" onClick={() => void stopRun(runAtual.id)} />
              </Tooltip>
            ) : (
              <Tooltip content="Rodar de novo">
                <IconButton icon={Play} label="Rodar de novo" size={24} onClick={() => void restartRun(runAtual.id)} />
              </Tooltip>
            )}
            {runAtual.running && (
              <Tooltip content="Reiniciar">
                <IconButton icon={RotateCw} label="Reiniciar" size={24} onClick={() => void restartRun(runAtual.id)} />
              </Tooltip>
            )}
            <Tooltip content="Limpar a saída">
              <IconButton icon={Eraser} label="Limpar a saída" size={24} onClick={() => clearRun(runAtual.id)} />
            </Tooltip>
          </>
        )}
        {mostrarTerm && termAtual && (
          <>
            <Tooltip content="Limpar o terminal">
              <IconButton icon={Eraser} label="Limpar o terminal" size={24} onClick={() => instanciaDe(termAtual.id)?.term.clear()} />
            </Tooltip>
            <Tooltip content="Fechar o terminal (encerra o shell e o que ele iniciou)">
              <IconButton icon={Trash2} label="Fechar o terminal" size={24} tone="danger" onClick={() => void closeTerm(termAtual.id)} />
            </Tooltip>
          </>
        )}
        <span aria-hidden className="mx-0.5 h-4 w-px bg-line" />
        <NovoTerminal />
        <Tooltip content="Recolher o painel (Ctrl+J) — os processos continuam rodando">
          <IconButton icon={PanelBottomClose} label="Recolher o painel" size={24} onClick={() => setDockOpen(false)} />
        </Tooltip>
      </div>
      {mostrarTerm && termAtual ? <TerminalPane key={termAtual.id} id={termAtual.id} /> : runAtual && <Saida run={runAtual} />}
    </section>
  );
}
