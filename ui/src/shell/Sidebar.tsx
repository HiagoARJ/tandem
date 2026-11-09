/**
 * Barra lateral: contas (com acento próprio) -> projetos colapsáveis -> conversas.
 *
 * Porte de `ui-leptos/src/sidebar.rs`, com o mesmo comportamento: busca por título/prompt/pasta,
 * "mostrar mais" a cada 8 conversas, fixar/renomear/arquivar, menu de contexto do projeto com
 * "copiar histórico para outra conta" e o botão "Abrir pasta".
 *
 * Decisões de desempenho (a barra lateral é a lista mais longa do app):
 * - o vidro está **só** no `<aside>`. Nenhuma linha tem `backdrop-filter`; o hover é
 *   `bg-row-hover`, que é uma cor translúcida e não cria camada de composição;
 * - a cascata de entrada tem teto (`stagger`), senão o 200º projeto entraria segundos depois;
 * - o acento da conta entra uma vez, no `<section>` da conta, como `--acc`. Todas as linhas
 *   herdam — nada de recalcular cor por item.
 */

import { AnimatePresence, motion } from "motion/react";
import {
  Archive,
  ArchiveRestore,
  ChevronRight,
  Copy,
  Ellipsis,
  FolderOpen,
  FolderSearch,
  FolderX,
  Inbox,
  Pencil,
  PieChart,
  Pin,
  PinOff,
  Plus,
  RefreshCw,
  TriangleAlert,
  Users,
} from "lucide-react";
import { useEffect, useMemo, useRef, useState, type CSSProperties } from "react";
import { toast } from "sonner";
import { cn } from "../lib/cn";
import { collapseVariants, reflow, slide, stagger } from "../lib/motion";
import { api } from "../lib/tauri";
import { highlight, relTime, fullTime } from "../lib/format";
import type { AccountTree, PickedFolder, ProjectNode, SessionItem } from "../lib/types";
import { fail, useApp } from "../stores/app";
import { Badge, Counter, Dot } from "../components/Badge";
import { IconButton } from "../components/Button";
import { EmptyState, SkeletonRows } from "../components/Glass";
import { SearchInput, TextInput, Switch } from "../components/controls";
import { Tooltip } from "../components/Tooltip";
import { CopyProjectDialog, OpenFolderDialog, PickFolderButton, type CopyTarget } from "./dialogs";

/** Conversas mostradas por projeto antes do "mostrar mais". */
const PAGE = 8;

/** A conversa casa com a busca? (Título ou primeiro prompt, como no Leptos.) */
function matches(q: string, s: SessionItem): boolean {
  return s.title.toLowerCase().includes(q) || (s.first_prompt?.toLowerCase().includes(q) ?? false);
}

/** Texto com o termo buscado realçado. */
function Hl({ text, query }: { text: string; query: string }) {
  if (!query.trim()) return <>{text}</>;
  return (
    <>
      {highlight(text, query).map((p, i) => (p.hit ? <mark key={i}>{p.t}</mark> : <span key={i}>{p.t}</span>))}
    </>
  );
}

/* =============================================================================================
   Conversa
   ============================================================================================= */

function SessionRow({ session, project, query, index }: { session: SessionItem; project: string; query: string; index: number }) {
  const open = useApp((s) => s.open);
  const active = useApp((s) =>
    s.tabs.some((t) => t.id === s.active && t.kind.kind === "chat" && t.kind.target.session?.id === session.id),
  );
  const [editing, setEditing] = useState(false);

  const abrir = () =>
    open({
      kind: "chat",
      target: { account: session.account, project, session: { id: session.id, path: session.path, title: session.title } },
    });

  const agir = async (o: "pin" | "archive") => {
    try {
      if (o === "pin") await api.pinSession(session.account, session.id, !session.pinned);
      else await api.archiveSession(session.account, session.id, !session.archived);
    } catch (e) {
      fail("Conversa", e);
    }
  };

  const tip = [
    session.first_prompt ?? "",
    `${session.prompts} prompt(s) · ${session.assistant_messages} resposta(s)`,
    `Criada ${fullTime(session.started)} · atualizada ${fullTime(session.updated)}`,
  ]
    .filter(Boolean)
    .join("\n");

  if (editing) {
    return (
      <li className="px-1 py-0.5">
        <TextInput
          autoFocus
          defaultValue={session.custom_title ?? session.title}
          className="h-7"
          onBlur={() => setEditing(false)}
          onKeyDown={(e) => {
            if (e.key === "Escape") {
              setEditing(false);
              return;
            }
            if (e.key !== "Enter") return;
            const t = (e.currentTarget as HTMLInputElement).value.trim();
            setEditing(false);
            void api.renameSession(session.account, session.id, t || null).catch((err) => fail("Renomear", err));
          }}
        />
      </li>
    );
  }

  return (
    <motion.li
      layout="position"
      initial={{ opacity: 0, x: -6 }}
      animate={{ opacity: 1, x: 0 }}
      exit={{ opacity: 0, x: -10 }}
      transition={{ ...slide, delay: stagger(index) }}
      className={cn(
        "group relative flex items-center rounded-sm transition-colors",
        session.archived && "opacity-55",
        active ? "bg-acc-soft" : "hover:bg-row-hover",
      )}
    >
      {/* Risco na cor da conta na conversa aberta. */}
      {active && <span aria-hidden className="absolute top-1.5 bottom-1.5 -left-px w-[2px] rounded-full bg-acc" />}
      <Tooltip content={tip} side="right" className="flex min-w-0 flex-1">
        <button type="button" onClick={abrir} className="flex min-w-0 flex-1 cursor-pointer items-center gap-1.5 py-[5px] pr-1 pl-2 text-left text-sm">
          {session.pinned && <Pin size={10} strokeWidth={2.4} className="shrink-0 text-acc-text" />}
          <span className="ellipsis min-w-0 flex-1">
            <Hl text={session.title} query={query} />
          </span>
          {/* As ações substituem os metadados no hover: não cabem os dois. */}
          <span className="flex shrink-0 items-center gap-1.5 group-hover:hidden">
            <span className="text-2xs text-muted">{relTime(session.updated)}</span>
            <Counter title="prompts">{session.prompts}</Counter>
          </span>
        </button>
      </Tooltip>
      <span className="hidden shrink-0 pr-0.5 group-hover:flex">
        <IconButton
          icon={session.pinned ? PinOff : Pin}
          label={session.pinned ? "Desafixar" : "Fixar"}
          size={22}
          onClick={() => void agir("pin")}
        />
        <IconButton icon={Pencil} label="Renomear (Enter salva, vazio volta ao original)" size={22} onClick={() => setEditing(true)} />
        <IconButton
          icon={session.archived ? ArchiveRestore : Archive}
          label={session.archived ? "Desarquivar" : "Arquivar"}
          size={22}
          onClick={() => void agir("archive")}
        />
      </span>
    </motion.li>
  );
}

/* =============================================================================================
   Projeto
   ============================================================================================= */

function ProjectRow({
  account,
  project,
  query,
  searching,
  index,
  onCopy,
}: {
  account: string;
  project: ProjectNode;
  query: string;
  searching: boolean;
  index: number;
  onCopy: (t: CopyTarget) => void;
}) {
  const open = useApp((s) => s.open);
  const reloadTree = useApp((s) => s.reloadTree);
  const [expanded, setExpanded] = useState(false);
  const [showAll, setShowAll] = useState(false);
  const [menu, setMenu] = useState(false);
  // Buscando, tudo abre: é o resultado da busca que interessa, não o estado de expansão.
  const aberto = searching || expanded;
  const total = project.sessions.length;
  const visiveis = searching || showAll ? project.sessions : project.sessions.slice(0, PAGE);

  return (
    <motion.div
      layout="position"
      initial={{ opacity: 0, x: -8 }}
      animate={{ opacity: 1, x: 0 }}
      transition={{ ...slide, delay: stagger(index) }}
      className="ml-2 border-l-2 border-l-acc-line"
    >
      <div
        className={cn("flex items-center rounded-sm pr-0.5 transition-colors", menu ? "bg-row-hover" : "hover:bg-row-hover")}
        onContextMenu={(e) => {
          e.preventDefault();
          setMenu(true);
        }}
      >
        <Tooltip content={project.path} side="right" className="flex min-w-0 flex-1">
          <button
            type="button"
            onClick={() => setExpanded((v) => !v)}
            aria-expanded={aberto}
            className="flex min-w-0 flex-1 cursor-pointer items-center gap-1.5 rounded-sm px-1.5 py-1 text-left text-sm text-fg-2"
          >
            <motion.span animate={{ rotate: aberto ? 90 : 0 }} transition={slide} className="flex shrink-0 text-muted">
              <ChevronRight size={13} />
            </motion.span>
            <span className="ellipsis min-w-0 flex-1">
              <Hl text={project.name} query={query} />
            </span>
            {project.also_in.length > 0 && (
              <Tooltip
                content={`Esta pasta também tem histórico em: ${project.also_in.join(", ")}. Aqui aparecem só as conversas atribuídas a esta conta.`}
              >
                <TriangleAlert size={12} className="shrink-0 text-warn-text" />
              </Tooltip>
            )}
            {project.override_account && (
              <Badge tone="neutral" title="Conta definida manualmente para esta pasta">
                manual
              </Badge>
            )}
            {project.manual && total === 0 && (
              <Badge tone="acc" title="Pasta aberta à mão, ainda sem conversa">
                nova
              </Badge>
            )}
            <Counter>{total}</Counter>
          </button>
        </Tooltip>
        <IconButton icon={Ellipsis} label="Mais ações (ou clique com o botão direito)" size={22} onClick={() => setMenu((v) => !v)} />
        <IconButton
          icon={Plus}
          label="Nova conversa neste projeto"
          size={22}
          tone="accent"
          onClick={() => open({ kind: "chat", target: { account, project: project.path, session: null } })}
        />
      </div>

      {/* Menu de contexto do projeto. Vidro nível 3 porque flutua sobre a lista. */}
      <AnimatePresence>
        {menu && (
          <motion.div
            role="menu"
            initial={{ opacity: 0, y: -4, scale: 0.98 }}
            animate={{ opacity: 1, y: 0, scale: 1 }}
            exit={{ opacity: 0, y: -4, scale: 0.98 }}
            transition={slide}
            onPointerLeave={() => setMenu(false)}
            className="glass-3 mt-0.5 ml-2 flex flex-col gap-0.5 rounded-md p-1"
          >
            <button
              type="button"
              role="menuitem"
              className="flex items-center gap-2 rounded-xs px-2 py-1.5 text-left text-sm text-fg-2 hover:bg-row-hover hover:text-fg"
              onClick={() => {
                setMenu(false);
                onCopy({ project: project.path, name: project.name, from: account });
              }}
            >
              <Copy size={13} className="shrink-0" />
              Copiar histórico para outra conta…
            </button>
            <button
              type="button"
              role="menuitem"
              className="flex items-center gap-2 rounded-xs px-2 py-1.5 text-left text-sm text-fg-2 hover:bg-row-hover hover:text-fg"
              onClick={() => {
                setMenu(false);
                void api.revealPath(project.path).catch((e) => fail("Explorer", e));
              }}
            >
              <FolderOpen size={13} className="shrink-0" />
              Abrir a pasta no Explorer
            </button>
            {project.manual && (
              <button
                type="button"
                role="menuitem"
                className="flex items-center gap-2 rounded-xs px-2 py-1.5 text-left text-sm text-fg-2 hover:bg-row-hover hover:text-fg"
                onClick={() => {
                  setMenu(false);
                  void api
                    .forgetFolder(project.path)
                    .then(() => toast.success("Pasta tirada da lista (as conversas ficam)."))
                    .then(() => void reloadTree())
                    .catch((e) => fail("Tirar da lista", e));
                }}
              >
                <FolderX size={13} className="shrink-0" />
                Tirar da lista de pastas abertas
              </button>
            )}
          </motion.div>
        )}
      </AnimatePresence>

      <AnimatePresence initial={false}>
        {aberto && (
          <motion.div variants={collapseVariants} initial="initial" animate="animate" exit="exit" transition={reflow} className="overflow-hidden">
            <ul className="mb-1 list-none pl-3.5">
              <AnimatePresence initial={false}>
                {visiveis.map((s, i) => (
                  <SessionRow key={s.id || s.path} session={s} project={project.path} query={query} index={i} />
                ))}
              </AnimatePresence>
            </ul>
            {total > PAGE && !searching && !showAll && (
              <button
                type="button"
                onClick={() => setShowAll(true)}
                className="mb-1.5 ml-5 cursor-pointer rounded-xs px-1.5 py-0.5 text-xs text-accent-text hover:bg-row-hover"
              >
                {`mostrar mais ${total - PAGE}`}
              </button>
            )}
          </motion.div>
        )}
      </AnimatePresence>
    </motion.div>
  );
}

/* =============================================================================================
   Conta
   ============================================================================================= */

function AccountSection({ tree, query, searching, onCopy }: { tree: AccountTree; query: string; searching: boolean; onCopy: (t: CopyTarget) => void }) {
  const [collapsed, setCollapsed] = useState(false);
  const projetos = tree.projects;
  const conversas = useMemo(() => projetos.reduce((n, p) => n + p.sessions.length, 0), [projetos]);

  return (
    // O acento da conta entra UMA vez aqui; tudo abaixo herda `--acc`.
    <section className="mb-1.5" style={{ "--acc": tree.color } as CSSProperties}>
      <button
        type="button"
        onClick={() => setCollapsed((v) => !v)}
        aria-expanded={!collapsed}
        className="flex w-full cursor-pointer items-center gap-2 rounded-sm px-2 py-1.5 text-left text-sm font-semibold transition-colors hover:bg-row-hover"
      >
        <motion.span animate={{ rotate: collapsed ? 0 : 90 }} transition={slide} className="flex shrink-0 text-muted">
          <ChevronRight size={13} />
        </motion.span>
        <Dot color={tree.color} />
        <span className="ellipsis">{tree.name}</span>
        {tree.is_default && <Badge tone="neutral">padrão</Badge>}
        <span className="tabular ml-auto shrink-0 text-2xs font-normal text-muted">{`${projetos.length} · ${conversas}`}</span>
      </button>
      <AnimatePresence initial={false}>
        {!collapsed && (
          <motion.div variants={collapseVariants} initial="initial" animate="animate" exit="exit" transition={reflow} className="overflow-hidden">
            {projetos.map((p, i) => (
              <ProjectRow key={p.path} account={tree.account} project={p} query={query} searching={searching} index={i} onCopy={onCopy} />
            ))}
            {projetos.length === 0 && (
              <p className="px-2 py-1.5 text-xs text-muted">
                {searching ? "Nenhum resultado nesta conta." : "Nenhuma conversa. Use “Abrir pasta” aqui embaixo para começar numa pasta."}
              </p>
            )}
          </motion.div>
        )}
      </AnimatePresence>
    </section>
  );
}

/* =============================================================================================
   Barra lateral
   ============================================================================================= */

export function Sidebar() {
  const tree = useApp((s) => s.tree);
  const treeLoading = useApp((s) => s.treeLoading);
  const treeLoaded = useApp((s) => s.treeLoaded);
  const reloadTree = useApp((s) => s.reloadTree);
  const open = useApp((s) => s.open);
  const [query, setQuery] = useState("");
  const [showArchived, setShowArchived] = useState(false);
  const [picked, setPicked] = useState<PickedFolder | null>(null);
  const [copyTarget, setCopyTarget] = useState<CopyTarget | null>(null);
  const busca = useRef<HTMLDivElement>(null);

  // Ctrl+F foca a busca da barra lateral (é o que a tecla faz em todo app de conversa).
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.ctrlKey && e.key.toLowerCase() === "f") {
        e.preventDefault();
        busca.current?.querySelector("input")?.focus();
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  const q = query.trim().toLowerCase();
  const searching = q.length > 0;

  /** Árvore filtrada pela busca e pelas arquivadas. Mesma regra do Leptos. */
  const filtrada = useMemo<AccountTree[]>(
    () =>
      tree.map((acc) => ({
        ...acc,
        projects: acc.projects
          .map((p) => {
            const projHit = !!q && (p.name.toLowerCase().includes(q) || p.path.toLowerCase().includes(q));
            const sessions = p.sessions.filter((s) => (showArchived || !s.archived) && (!q || projHit || matches(q, s)));
            return { ...p, sessions, _hit: projHit };
          })
          .filter((p) => !q || p.sessions.length > 0 || p._hit),
      })),
    [tree, q, showArchived],
  );

  const vazio = treeLoaded && !treeLoading && filtrada.every((a) => a.projects.length === 0);

  return (
    <aside
      className="glass-chrome relative z-20 flex min-h-0 w-[var(--w-sidebar)] shrink-0 flex-col border-r border-line"
      aria-label="Contas, projetos e conversas"
    >
      <div ref={busca} className="shrink-0 px-2.5 pt-2.5 pb-2">
        <SearchInput value={query} onChange={setQuery} placeholder="Buscar conversas e projetos" />
      </div>

      {/* A ÁREA ROLÁVEL não tem vidro: o vidro é do `<aside>`. Com 300 projetos isso é a
          diferença entre rolar liso e rolar aos trancos. */}
      <div className="min-h-0 flex-1 overflow-y-auto overflow-x-hidden px-1.5 pb-3">
        {!treeLoaded && treeLoading && <SkeletonRows rows={9} className="px-1.5 pt-1.5" />}
        {treeLoaded &&
          filtrada.map((acc) => <AccountSection key={acc.account} tree={acc} query={query} searching={searching} onCopy={setCopyTarget} />)}
        {vazio && searching && (
          <EmptyState plain icon={FolderSearch} title="Nada encontrado" description={`Nenhuma conversa ou projeto casa com “${query}”.`} className="py-8" />
        )}
        {vazio && !searching && (
          <EmptyState
            plain
            icon={Inbox}
            title="Nenhuma conversa ainda"
            description="Escolha uma pasta para começar. Ela fica salva e volta na próxima abertura do app."
            action={<PickFolderButton onPicked={setPicked} />}
            className="py-8"
          />
        )}
      </div>

      {/* Rodapé em duas linhas. A segunda linha é só de ÍCONES com dica de ferramenta: com
          "Consumo" e "Contas" escritos por extenso, o rodapé estourava a largura da barra
          lateral e o último botão era cortado (foi o que o usuário viu). */}
      <div className="flex shrink-0 flex-col gap-1.5 border-t border-line px-2.5 py-2">
        <PickFolderButton onPicked={setPicked} />
        <div className="flex min-w-0 items-center gap-0.5">
          <Switch checked={showArchived} onChange={setShowArchived} label={<span className="text-xs">arquivadas</span>} />
          <span className="min-w-2 flex-1" />
          <Tooltip content="Recarregar conversas">
            <IconButton
              icon={RefreshCw}
              label="Recarregar conversas"
              size={28}
              onClick={() => void reloadTree()}
              className={cn(treeLoading && "[&>svg]:animate-spin")}
            />
          </Tooltip>
          <Tooltip content="Consumo — tokens, custo e limites por conta">
            <IconButton icon={PieChart} label="Consumo" size={28} onClick={() => open({ kind: "usage" })} />
          </Tooltip>
          <Tooltip content="Contas — login, cores, regras de pasta">
            <IconButton icon={Users} label="Contas" size={28} onClick={() => open({ kind: "accounts" })} />
          </Tooltip>
        </div>
      </div>

      <OpenFolderDialog picked={picked} onClose={() => setPicked(null)} />
      <CopyProjectDialog target={copyTarget} onClose={() => setCopyTarget(null)} />
    </aside>
  );
}
