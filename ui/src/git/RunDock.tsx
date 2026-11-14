/**
 * Painel "Execução": a saída dos scripts do `package.json` iniciados no painel de git, embaixo
 * da área de conversa — como o terminal integrado de um editor.
 *
 * Uma aba por execução. A saída acompanha o fim enquanto o usuário não rola para cima; se ele
 * subir para ler um erro, a rolagem fica onde está até ele voltar ao fim.
 *
 * Endereços `http://localhost:3000` na saída são links: o ouvinte de cliques do `App` abre no
 * navegador padrão.
 */

import { ChevronDown, Eraser, Play, RotateCw, Square, X } from "lucide-react";
import { useEffect, useLayoutEffect, useMemo, useRef, type CSSProperties } from "react";
import { cn } from "../lib/cn";
import { baseName } from "../lib/format";
import { IconButton } from "../components/Button";
import { Tooltip } from "../components/Tooltip";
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

export function RunDock() {
  const runs = useGit((s) => s.runs);
  const activeRun = useGit((s) => s.activeRun);
  const open = useGit((s) => s.dockOpen);
  const height = useGit((s) => s.dockHeight);
  const { setActiveRun, setDockOpen, setDockHeight, stopRun, removeRun, restartRun, clearRun } = useGit.getState();

  if (!open || runs.length === 0) return null;
  const atual = runs.find((r) => r.id === activeRun) ?? runs[runs.length - 1]!;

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
    <section aria-label="Execução de scripts" className="glass-chrome relative z-10 flex shrink-0 flex-col border-t border-line" style={{ height }}>
      <div onPointerDown={arrastar} className="absolute -top-[3px] right-0 left-0 z-10 h-[6px] cursor-ns-resize" aria-hidden />
      <div className="flex h-8 shrink-0 items-center gap-1 border-b border-line pr-1 pl-2">
        <div role="tablist" aria-label="Execuções" className="flex min-w-0 flex-1 items-center gap-0.5 overflow-x-auto [scrollbar-width:none] [&::-webkit-scrollbar]:hidden">
          {runs.map((r) => {
            const ativo = r.id === atual.id;
            const e = estado(r);
            return (
              <div
                key={r.id}
                role="tab"
                aria-selected={ativo}
                tabIndex={ativo ? 0 : -1}
                title={`${r.command}\n${r.cwd}\n${e.texto}`}
                onClick={() => setActiveRun(r.id)}
                onAuxClick={(ev) => ev.button === 1 && void removeRun(r.id)}
                onKeyDown={(ev) => (ev.key === "Enter" || ev.key === " ") && setActiveRun(r.id)}
                className={cn(
                  "group flex h-6 max-w-[240px] shrink-0 cursor-pointer items-center gap-1.5 rounded-sm pr-1 pl-2 text-xs transition-colors",
                  ativo ? "bg-row-active text-fg" : "text-muted hover:bg-row-hover hover:text-fg-2",
                )}
              >
                <span aria-hidden className={cn("h-[7px] w-[7px] shrink-0 rounded-full", r.running && "animate-pulse")} style={{ background: e.cor }} />
                <span className="ellipsis">
                  {baseName(r.cwd)} <span className="text-muted">·</span> {r.script}
                </span>
                <button
                  type="button"
                  tabIndex={-1}
                  aria-label={`Fechar ${r.script}`}
                  onClick={(ev) => {
                    ev.stopPropagation();
                    void removeRun(r.id);
                  }}
                  className={cn("flex h-4 w-4 shrink-0 items-center justify-center rounded-xs hover:bg-row-press hover:text-fg", ativo ? "opacity-70" : "opacity-0 group-hover:opacity-70")}
                >
                  <X size={11} />
                </button>
              </div>
            );
          })}
        </div>
        {atual.running ? (
          <Tooltip content="Parar (encerra o processo e os filhos)">
            <IconButton icon={Square} label="Parar" size={24} tone="danger" onClick={() => void stopRun(atual.id)} />
          </Tooltip>
        ) : (
          <Tooltip content="Rodar de novo">
            <IconButton icon={Play} label="Rodar de novo" size={24} onClick={() => void restartRun(atual.id)} />
          </Tooltip>
        )}
        {atual.running && (
          <Tooltip content="Reiniciar">
            <IconButton icon={RotateCw} label="Reiniciar" size={24} onClick={() => void restartRun(atual.id)} />
          </Tooltip>
        )}
        <Tooltip content="Limpar a saída">
          <IconButton icon={Eraser} label="Limpar a saída" size={24} onClick={() => clearRun(atual.id)} />
        </Tooltip>
        <Tooltip content="Recolher o painel (Ctrl+J) — os processos continuam rodando">
          <IconButton icon={ChevronDown} label="Recolher o painel de execução" size={24} onClick={() => setDockOpen(false)} />
        </Tooltip>
      </div>
      <Saida run={atual} />
    </section>
  );
}
