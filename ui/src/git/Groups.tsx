/**
 * Grupos de repositórios no painel de git: o usuário cria um grupo e organiza ARRASTANDO a linha
 * de título de um repositório para dentro dele (ou para "Sem grupo", para tirar).
 *
 * O arrastar é o nativo do HTML (`draggable` + `dataTransfer`), com um tipo próprio
 * ([`TIPO_ARRASTE`]): soltar arquivo de fora ou texto em cima de um grupo não faz nada.
 * Os grupos ficam no `localStorage` com as outras preferências do painel (`store.ts`).
 */

import { ChevronRight, Ellipsis, Layers, Pencil, Trash2 } from "lucide-react";
import { useEffect, useRef, useState, type DragEvent, type ReactNode } from "react";
import { cn } from "../lib/cn";
import { IconButton } from "../components/Button";
import { Menu } from "../components/Menu";
import { useGit, type Grupo } from "./store";

/** Tipo do `dataTransfer` de um repositório arrastado (o valor é o caminho). */
export const TIPO_ARRASTE = "application/x-tandem-repo";

/** Começa o arraste de um repositório (linha de título do `RepoCard`). */
export function comecarArraste(e: DragEvent, path: string): void {
  e.dataTransfer.setData(TIPO_ARRASTE, path);
  e.dataTransfer.effectAllowed = "move";
  useGit.setState({ arrastando: path });
}

export function terminarArraste(): void {
  useGit.setState({ arrastando: null });
}

/**
 * Alvo de soltura: só aceita repositório do painel. `sobre` acende enquanto o arraste passa por
 * cima. O alvo mais de dentro ganha (um card dentro de um grupo não acende o grupo também).
 */
export function useAlvo(soltar: (path: string) => void) {
  const [sobre, setSobre] = useState(false);
  const aceita = (e: DragEvent) => e.dataTransfer.types.includes(TIPO_ARRASTE);
  return {
    sobre,
    props: {
      onDragOver: (e: DragEvent) => {
        if (!aceita(e)) return;
        e.preventDefault();
        e.stopPropagation();
        e.dataTransfer.dropEffect = "move";
        if (!sobre) setSobre(true);
      },
      onDragLeave: (e: DragEvent) => {
        if (!e.currentTarget.contains(e.relatedTarget as Node | null)) setSobre(false);
      },
      onDrop: (e: DragEvent) => {
        setSobre(false);
        if (!aceita(e)) return;
        e.preventDefault();
        e.stopPropagation();
        const path = e.dataTransfer.getData(TIPO_ARRASTE);
        terminarArraste();
        if (path) soltar(path);
      },
    },
  };
}

/** Nome do grupo, editável no lugar (Enter grava, Esc desiste). */
function NomeEditavel({ grupo, onFim }: { grupo: Grupo; onFim: () => void }) {
  const ref = useRef<HTMLInputElement>(null);
  const [valor, setValor] = useState(grupo.name);
  useEffect(() => {
    ref.current?.focus();
    ref.current?.select();
  }, []);
  const gravar = () => {
    useGit.getState().renameGroup(grupo.id, valor);
    onFim();
  };
  return (
    <input
      ref={ref}
      value={valor}
      aria-label="Nome do grupo"
      onChange={(e) => setValor(e.target.value)}
      onBlur={gravar}
      onKeyDown={(e) => {
        if (e.key === "Enter") gravar();
        if (e.key === "Escape") onFim();
      }}
      className="h-6 min-w-0 flex-1 rounded-sm border border-accent-text bg-surface-2 px-1.5 text-xs font-semibold text-fg outline-none"
    />
  );
}

export function GrupoSecao({ grupo, total, editando, onEditar, children }: { grupo: Grupo; total: number; editando: boolean; onEditar: (v: boolean) => void; children: ReactNode }) {
  const { toggleGroup, removeGroup, moveToGroup } = useGit.getState();
  const arrastando = useGit((s) => s.arrastando);
  const { sobre, props } = useAlvo((path) => moveToGroup(path, grupo.id));
  const [menu, setMenu] = useState<HTMLElement | null>(null);

  return (
    <section
      aria-label={`Grupo ${grupo.name}`}
      {...props}
      className={cn("border-b border-line transition-colors", sobre && "bg-accent-soft/30 outline-2 -outline-offset-2 outline-accent-text outline-dashed")}
    >
      <div className="group flex h-8 items-center gap-1 pr-1.5 pl-1.5">
        {editando ? (
          <span className="flex min-w-0 flex-1 items-center gap-1.5 pl-0.5">
            <Layers size={13} className="shrink-0 text-accent-text" />
            <NomeEditavel grupo={grupo} onFim={() => onEditar(false)} />
          </span>
        ) : (
          <button
            type="button"
            aria-expanded={!grupo.collapsed}
            onClick={() => toggleGroup(grupo.id)}
            onDoubleClick={() => onEditar(true)}
            title={`${grupo.name}\nDuplo clique para renomear · arraste repositórios para dentro`}
            className="flex min-w-0 flex-1 cursor-pointer items-center gap-1.5 rounded-sm py-1 pl-0.5 text-left hover:bg-row-hover"
          >
            <ChevronRight size={13} className={cn("shrink-0 text-muted transition-transform", !grupo.collapsed && "rotate-90")} />
            <Layers size={13} className="shrink-0 text-accent-text" />
            <span className="ellipsis text-xs font-semibold tracking-wide text-fg-2 uppercase">{grupo.name}</span>
            <span className="tabular shrink-0 rounded-full bg-surface-3 px-1.5 text-2xs text-fg-2">{total}</span>
          </button>
        )}
        <IconButton
          icon={Ellipsis}
          label={`Ações do grupo ${grupo.name}`}
          size={22}
          className="opacity-0 group-hover:opacity-100 focus-visible:opacity-100"
          onClick={(e) => setMenu(menu ? null : e.currentTarget)}
        />
        <Menu
          open={!!menu}
          anchor={menu}
          onClose={() => setMenu(null)}
          label={`Grupo ${grupo.name}`}
          width={240}
          items={[
            { label: "Renomear", icon: Pencil, onSelect: () => onEditar(true) },
            { label: "Apagar o grupo (os repositórios ficam)", icon: Trash2, danger: true, onSelect: () => removeGroup(grupo.id) },
          ]}
        />
      </div>
      {!grupo.collapsed && (
        <div className="pl-2.5">
          {children}
          {total === 0 && (
            <p className={cn("mx-1.5 mb-2 rounded-sm border border-dashed border-line px-2 py-2 text-center text-2xs text-muted", arrastando && "border-accent-text text-accent-text")}>
              Arraste repositórios para cá
            </p>
          )}
        </div>
      )}
    </section>
  );
}

/** Faixa "Sem grupo": soltar aqui tira o repositório do grupo. Só existe quando há grupos. */
export function SemGrupo({ total }: { total: number }) {
  const arrastando = useGit((s) => s.arrastando);
  const { sobre, props } = useAlvo((path) => useGit.getState().moveToGroup(path, null));
  return (
    <div
      {...props}
      className={cn(
        "flex h-7 items-center gap-1.5 border-b border-line-faint px-3 text-2xs font-semibold tracking-wide text-muted uppercase transition-colors",
        arrastando && "text-fg-2",
        sobre && "bg-accent-soft/30 text-accent-text outline-2 -outline-offset-2 outline-accent-text outline-dashed",
      )}
    >
      Sem grupo
      <span className="tabular rounded-full bg-surface-3 px-1.5 font-normal text-fg-2">{total}</span>
      {arrastando && <span className="ml-auto font-normal tracking-normal normal-case">solte aqui para tirar do grupo</span>}
    </div>
  );
}
