/**
 * Barra de conversas (à DIREITA da janela; o git fica à esquerda): contas (com acento próprio) ->
 * projetos colapsáveis -> conversas.
 *
 * Porte de `ui-leptos/src/sidebar.rs`, com o mesmo comportamento: busca por título/prompt/pasta,
 * "mostrar mais" a cada 8 conversas, fixar/renomear/arquivar, menu de contexto do projeto com
 * "copiar histórico para outra conta" e o botão "Abrir pasta".
 *
 * ===== USABILIDADE (o que a revisão de UX mudou e por quê) =====
 * - **Menos ruído por linha.** Antes cada projeto mostrava contador em pílula + "…" + "+" o
 *   tempo todo (27 projetos = 81 controles). Agora o número é texto discreto, e as ações
 *   aparecem só no hover ou no foco, no lugar dele.
 * - **Temporários e antigos recolhidos.** Pastas `scratch-AAAA-MM-DD-…`, `tmp…` e qualquer coisa
 *   em `AppData\Local\Temp` vão para o grupo "Temporários"; projetos parados há mais de 30 dias
 *   vão para "Mais antigos". Os dois ficam no fim da conta, recolhidos, com a contagem à vista —
 *   nada some: um clique abre (e o app lembra), a busca procura em tudo, e o grupo abre sozinho se
 *   a conversa aberta estiver lá dentro.
 * - **Teclado de árvore.** A lista inteira é UMA parada de Tab (tabindex "itinerante"); dentro
 *   dela ↑/↓ andam, → abre/entra, ← fecha/sobe, Home/End vão às pontas, Enter abre, F2 renomeia
 *   a conversa e Shift+F10 (ou a tecla de menu) abre o menu da linha. Antes eram 3 paradas de Tab
 *   por projeto, e 45 Tabs não passavam da terceira pasta.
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
  ChevronDown,
  ChevronRight,
  Clock,
  Copy,
  Ellipsis,
  FlaskConical,
  FolderOpen,
  FolderSearch,
  FolderX,
  Inbox,
  MessageSquarePlus,
  Pencil,
  PieChart,
  Pin,
  PinOff,
  Plus,
  RefreshCw,
  TriangleAlert,
  Users,
} from "lucide-react";
import { useEffect, useMemo, useRef, useState, type CSSProperties, type KeyboardEvent as RKeyboardEvent, type ReactNode } from "react";
import { toast } from "sonner";
import { cn } from "../lib/cn";
import { collapseVariants, reflow, slide, stagger } from "../lib/motion";
import { api } from "../lib/tauri";
import { highlight, relTime, fullTime, parseMs } from "../lib/format";
import { isTempProject, type AccountTree, type PickedFolder, type ProjectNode, type SessionItem } from "../lib/types";
import { fail, useApp } from "../stores/app";
import { useUi } from "../stores/ui";
import { Badge, Dot } from "../components/Badge";
import { IconButton } from "../components/Button";
import { EmptyState, SkeletonRows } from "../components/Glass";
import { SearchInput, TextInput, Switch } from "../components/controls";
import { Menu, type MenuEntry } from "../components/Menu";
import { Tooltip } from "../components/Tooltip";
import { CopyProjectDialog, OpenFolderDialog, PickFolderButton, type CopyTarget } from "./dialogs";

/** Conversas mostradas por projeto antes do "mostrar mais". */
const PAGE = 8;
/** Projeto parado há mais que isto vai para "Mais antigos". */
const OLD_DAYS = 30;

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

/** Tecla que abre o menu de contexto pelo teclado (Shift+F10 ou a tecla de menu do Windows). */
function isMenuKey(e: RKeyboardEvent): boolean {
  return e.key === "ContextMenu" || (e.shiftKey && e.key === "F10");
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
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);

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

  const itens: MenuEntry[] = [
    { label: "Abrir", icon: MessageSquarePlus, onSelect: abrir, hint: "Enter" },
    { label: session.pinned ? "Desafixar" : "Fixar no topo", icon: session.pinned ? PinOff : Pin, onSelect: () => void agir("pin") },
    { label: "Renomear", icon: Pencil, onSelect: () => setEditing(true), hint: "F2" },
    "sep",
    { label: session.archived ? "Desarquivar" : "Arquivar", icon: session.archived ? ArchiveRestore : Archive, onSelect: () => void agir("archive") },
  ];

  if (editing) {
    return (
      <li className="px-1 py-0.5">
        <TextInput
          autoFocus
          defaultValue={session.custom_title ?? session.title}
          aria-label="Novo título da conversa (Enter salva, Esc cancela, vazio volta ao original)"
          className="h-7"
          onBlur={() => setEditing(false)}
          onKeyDown={(e) => {
            if (e.key === "Escape") {
              e.stopPropagation();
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
        active ? "bg-acc-soft" : menu ? "bg-row-hover" : "hover:bg-row-hover",
      )}
      onContextMenu={(e) => {
        e.preventDefault();
        setMenu({ x: e.clientX, y: e.clientY });
      }}
    >
      {/* Risco na cor da conta na conversa aberta. */}
      {active && <span aria-hidden className="absolute top-1.5 bottom-1.5 -left-px w-[2px] rounded-full bg-acc" />}
      <Tooltip content={tip} side="left" className="flex min-w-0 flex-1">
        <button
          type="button"
          data-nav
          tabIndex={-1}
          aria-current={active ? "page" : undefined}
          onClick={abrir}
          onKeyDown={(e) => {
            if (e.key === "F2") {
              e.preventDefault();
              setEditing(true);
            } else if (isMenuKey(e)) {
              e.preventDefault();
              const r = e.currentTarget.getBoundingClientRect();
              setMenu({ x: r.left + 24, y: r.bottom });
            }
          }}
          className="flex min-w-0 flex-1 cursor-pointer items-center gap-1.5 rounded-sm py-[5px] pr-1 pl-2 text-left text-sm focus-visible:outline-offset-[-2px]"
        >
          {session.pinned && <Pin size={10} strokeWidth={2.4} className="shrink-0 text-acc-text" aria-label="fixada" />}
          <span className={cn("ellipsis min-w-0 flex-1", active ? "text-fg" : "text-fg-2")}>
            <Hl text={session.title} query={query} />
          </span>
          {/* Só a hora: a contagem de prompts está na dica. As ações tomam este lugar no hover. */}
          <span className="tabular shrink-0 text-2xs text-muted group-hover:hidden">{relTime(session.updated)}</span>
        </button>
      </Tooltip>
      <span className="hidden shrink-0 pr-0.5 group-hover:flex">
        <IconButton
          icon={session.pinned ? PinOff : Pin}
          label={session.pinned ? "Desafixar" : "Fixar"}
          size={22}
          tabIndex={-1}
          onClick={() => void agir("pin")}
        />
        <IconButton icon={Pencil} label="Renomear (F2)" size={22} tabIndex={-1} onClick={() => setEditing(true)} />
        <IconButton
          icon={session.archived ? ArchiveRestore : Archive}
          label={session.archived ? "Desarquivar" : "Arquivar"}
          size={22}
          tabIndex={-1}
          onClick={() => void agir("archive")}
        />
      </span>
      <Menu open={!!menu} at={menu} onClose={() => setMenu(null)} items={itens} label={`Conversa ${session.title}`} />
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
  const [menu, setMenu] = useState<{ x: number; y: number } | null>(null);
  // Buscando, tudo abre: é o resultado da busca que interessa, não o estado de expansão.
  const aberto = searching || expanded;
  const total = project.sessions.length;
  const visiveis = searching || showAll ? project.sessions : project.sessions.slice(0, PAGE);

  const novaConversa = () => open({ kind: "chat", target: { account, project: project.path, session: null } });

  const itens: MenuEntry[] = [
    { label: "Nova conversa aqui", icon: MessageSquarePlus, onSelect: novaConversa, hint: "Ctrl+Enter" },
    "sep",
    { label: "Copiar histórico para outra conta…", icon: Copy, onSelect: () => onCopy({ project: project.path, name: project.name, from: account }) },
    { label: "Abrir a pasta no Explorer", icon: FolderOpen, onSelect: () => void api.revealPath(project.path).catch((e) => fail("Explorer", e)) },
  ];
  if (project.manual) {
    itens.push({
      label: "Tirar da lista de pastas abertas",
      icon: FolderX,
      onSelect: () =>
        void api
          .forgetFolder(project.path)
          .then(() => toast.success("Pasta tirada da lista (as conversas ficam)."))
          .then(() => void reloadTree())
          .catch((e) => fail("Tirar da lista", e)),
    });
  }

  return (
    <motion.div
      layout="position"
      initial={{ opacity: 0, x: -8 }}
      animate={{ opacity: 1, x: 0 }}
      transition={{ ...slide, delay: stagger(index) }}
      data-nav-group
      className="ml-2 border-l-2 border-l-acc-line"
    >
      <div
        className={cn("group flex items-center rounded-sm pr-0.5 transition-colors", menu ? "bg-row-hover" : "hover:bg-row-hover")}
        onContextMenu={(e) => {
          e.preventDefault();
          setMenu({ x: e.clientX, y: e.clientY });
        }}
      >
        <Tooltip content={`${project.path}\nBotão direito ou Shift+F10: mais ações`} side="left" className="flex min-w-0 flex-1">
          <button
            type="button"
            data-nav
            tabIndex={-1}
            onClick={() => setExpanded((v) => !v)}
            onKeyDown={(e) => {
              if (isMenuKey(e)) {
                e.preventDefault();
                const r = e.currentTarget.getBoundingClientRect();
                setMenu({ x: r.left + 24, y: r.bottom });
              } else if (e.key === "Enter" && e.ctrlKey) {
                e.preventDefault();
                novaConversa();
              }
            }}
            aria-expanded={aberto}
            className="flex min-w-0 flex-1 cursor-pointer items-center gap-1.5 rounded-sm px-1.5 py-1 text-left text-sm text-fg-2 focus-visible:outline-offset-[-2px]"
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
            {/* Contagem discreta; no hover/foco as duas ações tomam o lugar dela. */}
            {total > 0 && (
              <span className="tabular shrink-0 pr-1 text-2xs text-muted group-focus-within:hidden group-hover:hidden" aria-label={`${total} conversas`}>
                {total}
              </span>
            )}
          </button>
        </Tooltip>
        <span className={cn("shrink-0 items-center", menu ? "flex" : "hidden group-focus-within:flex group-hover:flex")}>
          <IconButton
            icon={Ellipsis}
            label="Mais ações (botão direito ou Shift+F10)"
            size={22}
            tabIndex={-1}
            onClick={(e) => {
              const r = e.currentTarget.getBoundingClientRect();
              setMenu(menu ? null : { x: r.right - 240, y: r.bottom + 4 });
            }}
          />
          <IconButton icon={Plus} label="Nova conversa neste projeto (Ctrl+Enter)" size={22} tone="accent" tabIndex={-1} onClick={novaConversa} />
        </span>
      </div>
      <Menu open={!!menu} at={menu} onClose={() => setMenu(null)} items={itens} label={`Projeto ${project.name}`} />

      <AnimatePresence initial={false}>
        {aberto && (
          <motion.div variants={collapseVariants} initial="initial" animate="animate" exit="exit" transition={reflow} className="overflow-hidden">
            <ul className="mb-1 list-none pl-3.5">
              <AnimatePresence initial={false}>
                {visiveis.map((s, i) => (
                  <SessionRow key={s.id || s.path} session={s} project={project.path} query={query} index={i} />
                ))}
              </AnimatePresence>
              {total === 0 && (
                <li className="py-1 pl-2 text-xs text-muted">
                  Nenhuma conversa ainda.{" "}
                  <button type="button" data-nav tabIndex={-1} onClick={novaConversa} className="cursor-pointer rounded-xs text-accent-text hover:underline">
                    Começar uma
                  </button>
                </li>
              )}
            </ul>
            {total > PAGE && !searching && !showAll && (
              <button
                type="button"
                data-nav
                tabIndex={-1}
                onClick={() => setShowAll(true)}
                className="mb-1.5 ml-3.5 flex cursor-pointer items-center gap-1 rounded-sm px-2 py-1 text-xs text-accent-text hover:bg-row-hover focus-visible:outline-offset-[-2px]"
              >
                <ChevronDown size={12} />
                {`Mostrar mais ${total - PAGE} conversa${total - PAGE === 1 ? "" : "s"}`}
              </button>
            )}
          </motion.div>
        )}
      </AnimatePresence>
    </motion.div>
  );
}

/* =============================================================================================
   Grupo recolhível (Temporários, Mais antigos)
   ============================================================================================= */

function ProjectGroup({
  id,
  account,
  icon: Icon,
  title,
  hint,
  count,
  forceOpen,
  children,
}: {
  id: string;
  account: string;
  icon: typeof Clock;
  title: string;
  hint: string;
  count: number;
  /** Abre mesmo recolhido (a conversa ativa está aqui dentro). */
  forceOpen: boolean;
  children: ReactNode;
}) {
  const chave = `${account}:${id}`;
  const salvo = useUi((s) => s.openGroups.includes(chave));
  const toggle = useUi((s) => s.toggleGroup);
  const aberto = salvo || forceOpen;
  return (
    <div data-nav-group className="mt-1">
      <Tooltip content={hint} side="left" className="flex min-w-0">
        <button
          type="button"
          data-nav
          tabIndex={-1}
          aria-expanded={aberto}
          onClick={() => toggle(chave)}
          className="ml-2 flex min-w-0 flex-1 cursor-pointer items-center gap-1.5 rounded-sm px-1.5 py-1 text-left text-xs text-muted transition-colors hover:bg-row-hover hover:text-fg-2 focus-visible:outline-offset-[-2px]"
        >
          <motion.span animate={{ rotate: aberto ? 90 : 0 }} transition={slide} className="flex shrink-0">
            <ChevronRight size={12} />
          </motion.span>
          <Icon size={12} className="shrink-0" />
          <span className="ellipsis min-w-0 flex-1 font-medium">{title}</span>
          <span className="tabular shrink-0 pr-1 text-2xs">{count}</span>
        </button>
      </Tooltip>
      <AnimatePresence initial={false}>
        {aberto && (
          <motion.div variants={collapseVariants} initial="initial" animate="animate" exit="exit" transition={reflow} className="overflow-hidden">
            {children}
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}

/* =============================================================================================
   Conta
   ============================================================================================= */

function AccountSection({
  tree,
  query,
  searching,
  activeSession,
  onCopy,
}: {
  tree: AccountTree;
  query: string;
  searching: boolean;
  activeSession: string | null;
  onCopy: (t: CopyTarget) => void;
}) {
  const [collapsed, setCollapsed] = useState(false);
  const projetos = tree.projects;
  const conversas = useMemo(() => projetos.reduce((n, p) => n + p.sessions.length, 0), [projetos]);

  // Três grupos, cada um na ordem por recência que o backend já entrega. Buscando, não há grupo:
  // o resultado vem inteiro e na ordem de recência.
  const { principais, antigos, temporarios } = useMemo(() => {
    if (searching) return { principais: projetos, antigos: [] as ProjectNode[], temporarios: [] as ProjectNode[] };
    const corte = Date.now() - OLD_DAYS * 86_400_000;
    const principais: ProjectNode[] = [];
    const antigos: ProjectNode[] = [];
    const temporarios: ProjectNode[] = [];
    for (const p of projetos) {
      if (isTempProject(p)) temporarios.push(p);
      else if ((parseMs(p.updated) ?? Infinity) < corte) antigos.push(p);
      else principais.push(p);
    }
    return { principais, antigos, temporarios };
  }, [projetos, searching]);

  const contem = (lista: ProjectNode[]) => !!activeSession && lista.some((p) => p.sessions.some((s) => s.id === activeSession));
  const linhas = (lista: ProjectNode[], base = 0) =>
    lista.map((p, i) => <ProjectRow key={p.path} account={tree.account} project={p} query={query} searching={searching} index={base + i} onCopy={onCopy} />);

  return (
    // O acento da conta entra UMA vez aqui; tudo abaixo herda `--acc`.
    <section data-nav-group className="mb-1.5" style={{ "--acc": tree.color } as CSSProperties} aria-label={`Conta ${tree.name}`}>
      <Tooltip content={`${projetos.length} projeto(s) · ${conversas} conversa(s)`} side="left" className="flex min-w-0">
        <button
          type="button"
          data-nav
          tabIndex={-1}
          onClick={() => setCollapsed((v) => !v)}
          aria-expanded={!collapsed}
          className="flex w-full min-w-0 cursor-pointer items-center gap-2 rounded-sm px-2 py-1.5 text-left text-sm font-semibold transition-colors hover:bg-row-hover focus-visible:outline-offset-[-2px]"
        >
          <motion.span animate={{ rotate: collapsed ? 0 : 90 }} transition={slide} className="flex shrink-0 text-muted">
            <ChevronRight size={13} />
          </motion.span>
          <Dot color={tree.color} />
          <span className="ellipsis min-w-0">{tree.name}</span>
          {tree.is_default && <Badge tone="neutral">padrão</Badge>}
          <span className="tabular ml-auto shrink-0 text-2xs font-normal text-muted">{`${conversas} conversa${conversas === 1 ? "" : "s"}`}</span>
        </button>
      </Tooltip>
      <AnimatePresence initial={false}>
        {!collapsed && (
          <motion.div variants={collapseVariants} initial="initial" animate="animate" exit="exit" transition={reflow} className="overflow-hidden">
            {linhas(principais)}
            {antigos.length > 0 && (
              <ProjectGroup
                id="old"
                account={tree.account}
                icon={Clock}
                title="Mais antigos"
                hint={`Projetos sem conversa nova há mais de ${OLD_DAYS} dias. A busca também procura aqui.`}
                count={antigos.length}
                forceOpen={contem(antigos)}
              >
                {linhas(antigos)}
              </ProjectGroup>
            )}
            {temporarios.length > 0 && (
              <ProjectGroup
                id="temp"
                account={tree.account}
                icon={FlaskConical}
                title="Temporários"
                hint="Pastas de rascunho: scratch-AAAA-MM-DD-…, tmp… e tudo dentro da pasta TEMP do Windows. A busca também procura aqui."
                count={temporarios.length}
                forceOpen={contem(temporarios)}
              >
                {linhas(temporarios)}
              </ProjectGroup>
            )}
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
   Navegação de árvore pelo teclado
   ============================================================================================= */

/** Linhas navegáveis visíveis, na ordem da tela. */
function navs(raiz: HTMLElement): HTMLElement[] {
  return [...raiz.querySelectorAll<HTMLElement>("[data-nav]")].filter((e) => e.offsetParent !== null);
}

/** Cabeçalho do grupo (conta, projeto, grupo recolhível) a que a linha pertence. */
function headOf(el: HTMLElement): HTMLElement | null {
  const g = el.closest<HTMLElement>("[data-nav-group]");
  if (!g) return null;
  const head = g.querySelector<HTMLElement>("[data-nav]");
  if (head && head !== el) return head;
  // `el` já é o cabeçalho: sobe para o grupo de fora.
  const fora = g.parentElement?.closest<HTMLElement>("[data-nav-group]");
  return fora?.querySelector<HTMLElement>("[data-nav]") ?? null;
}

/** Torna `el` a única parada de Tab da árvore (tabindex itinerante). */
function roam(raiz: HTMLElement, el: HTMLElement) {
  for (const n of raiz.querySelectorAll<HTMLElement>('[data-nav][tabindex="0"]')) if (n !== el) n.tabIndex = -1;
  el.tabIndex = 0;
}

function onTreeKey(e: RKeyboardEvent<HTMLDivElement>) {
  const raiz = e.currentTarget;
  const atual = (document.activeElement as HTMLElement | null)?.closest<HTMLElement>("[data-nav]");
  if (!atual || !raiz.contains(atual) || e.altKey || e.ctrlKey || e.metaKey) return;
  const lista = navs(raiz);
  const i = lista.indexOf(atual);
  const ir = (el: HTMLElement | null | undefined) => {
    if (!el) return;
    roam(raiz, el);
    el.focus();
    el.scrollIntoView({ block: "nearest" });
  };
  const exp = atual.getAttribute("aria-expanded");
  switch (e.key) {
    case "ArrowDown":
      ir(lista[i + 1]);
      break;
    case "ArrowUp":
      ir(lista[i - 1]);
      break;
    case "Home":
      ir(lista[0]);
      break;
    case "End":
      ir(lista[lista.length - 1]);
      break;
    case "ArrowRight":
      if (exp === "false") atual.click();
      else if (exp === "true") ir(lista[i + 1]);
      break;
    case "ArrowLeft":
      if (exp === "true") atual.click();
      else ir(headOf(atual));
      break;
    default:
      return;
  }
  e.preventDefault();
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
  const hidden = useUi((s) => s.sidebarHidden);
  // Conversa da aba ativa: abre o grupo recolhido em que ela estiver.
  const activeSession = useApp((s) => {
    const t = s.tabs.find((x) => x.id === s.active);
    return t?.kind.kind === "chat" ? (t.kind.target.session?.id ?? null) : null;
  });
  const [query, setQuery] = useState("");
  const [showArchived, setShowArchived] = useState(false);
  const [picked, setPicked] = useState<PickedFolder | null>(null);
  const [copyTarget, setCopyTarget] = useState<CopyTarget | null>(null);
  const busca = useRef<HTMLDivElement>(null);
  const arvore = useRef<HTMLDivElement>(null);

  // Ctrl+F foca a busca da barra lateral (é o que a tecla faz em todo app de conversa). Com a
  // barra recolhida, ela reabre primeiro.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.ctrlKey && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "f") {
        e.preventDefault();
        if (useUi.getState().sidebarHidden) useUi.getState().setSidebarHidden(false);
        setTimeout(() => busca.current?.querySelector("input")?.focus(), 0);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, []);

  // Tabindex itinerante: depois de cada render, garante que a árvore tenha UMA parada de Tab —
  // a conversa aberta, ou a primeira linha. (A que o usuário focou por último continua sendo.)
  useEffect(() => {
    const raiz = arvore.current;
    if (!raiz || raiz.querySelector('[data-nav][tabindex="0"]')) return;
    const alvo = raiz.querySelector<HTMLElement>('[data-nav][aria-current="page"]') ?? navs(raiz)[0];
    if (alvo) alvo.tabIndex = 0;
  });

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
      className={cn("glass-chrome relative z-20 min-h-0 w-[var(--w-sidebar)] shrink-0 flex-col border-l border-line", hidden ? "hidden" : "flex")}
      aria-label="Contas, projetos e conversas"
    >
      <div ref={busca} className="shrink-0 px-2.5 pt-2.5 pb-2">
        <SearchInput
          value={query}
          onChange={setQuery}
          placeholder="Buscar conversas (Ctrl+F)"
          onKeyDown={(e) => {
            // ↓ desce da busca para a primeira linha da lista.
            if (e.key === "ArrowDown" && arvore.current) {
              const el = navs(arvore.current)[0];
              if (el) {
                e.preventDefault();
                roam(arvore.current, el);
                el.focus();
              }
            }
          }}
        />
      </div>

      {/* A ÁREA ROLÁVEL não tem vidro: o vidro é do `<aside>`. Com 300 projetos isso é a
          diferença entre rolar liso e rolar aos trancos. */}
      <div
        ref={arvore}
        role="navigation"
        aria-label="Conversas por conta e projeto. Setas navegam, Enter abre."
        onKeyDown={onTreeKey}
        onFocus={(e) => {
          const el = (e.target as HTMLElement).closest<HTMLElement>("[data-nav]");
          if (el && arvore.current) roam(arvore.current, el);
        }}
        className="min-h-0 flex-1 overflow-x-hidden overflow-y-auto px-1.5 pb-3"
      >
        {!treeLoaded && treeLoading && <SkeletonRows rows={9} className="px-1.5 pt-1.5" />}
        {treeLoaded &&
          filtrada.map((acc) => (
            <AccountSection key={acc.account} tree={acc} query={query} searching={searching} activeSession={activeSession} onCopy={setCopyTarget} />
          ))}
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
          <Switch checked={showArchived} onChange={setShowArchived} label={<span className="text-xs whitespace-nowrap">Arquivadas</span>} />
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
