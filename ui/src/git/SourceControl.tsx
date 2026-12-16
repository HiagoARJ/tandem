/**
 * Painel "Controle de código": a coluna da ESQUERDA da janela (as conversas ficam à direita).
 *
 * Mostra, lado a lado como no VS Code com várias pastas, os repositórios git de onde o usuário
 * trabalha:
 * - os das pastas dos projetos com conversa recente (as mesmas da lista de conversas);
 * - os de pastas adicionadas à mão aqui ("Adicionar pasta") — uma pasta de trabalho com vários
 *   repositórios dentro mostra todos;
 * - as worktrees de cada um, como repositórios próprios.
 *
 * O repositório da conversa em foco sobe para o topo e fica marcado.
 *
 * Quando o estado é relido: ao abrir, ao voltar o foco para a janela, quando uma resposta do
 * Claude termina (ele provavelmente editou arquivos), a cada 30 s com a janela visível, e depois
 * de cada ação. Não há observador de arquivos: um `git status` sob demanda custa menos que vigiar
 * dezenas de `node_modules`.
 */

import { ChevronRight, CloudDownload, Ellipsis, Eye, FolderGit2, FolderMinus, FolderPlus, FoldVertical, GitGraph, Layers, RefreshCw, UnfoldVertical } from "lucide-react";
import { useEffect, useMemo, useRef, useState } from "react";
import { toast } from "sonner";
import { cn } from "../lib/cn";
import { baseName, parseMs } from "../lib/format";
import { api } from "../lib/tauri";
import { isTempProject } from "../lib/types";
import { fail, useApp } from "../stores/app";
import { useUi } from "../stores/ui";
import { IconButton } from "../components/Button";
import { EmptyState, SkeletonRows } from "../components/Glass";
import { Menu, type MenuEntry } from "../components/Menu";
import { SearchInput } from "../components/controls";
import { Tooltip } from "../components/Tooltip";
import { gitApi } from "./api";
import { BranchDialog, DiffDialog, WorktreeDialog, type DiffTarget } from "./dialogs";
import { Graph, GraphActions } from "./Graph";
import { GrupoSecao, SemGrupo } from "./Groups";
import { RepoCard } from "./RepoCard";
import { iniciarExecucoes, useGit } from "./store";
import { insidePath, samePath, type RepoStatus } from "./types";

/** Projeto sem conversa há mais que isto não entra na busca por repositórios. */
const OLD_DAYS = 30;
/** Intervalo da releitura periódica. */
const POLL_MS = 30_000;
/** A partir de quantos repositórios o campo de filtro aparece. */
const FILTER_FROM = 7;

/** Pastas em que procurar repositórios: os projetos recentes das conversas e o da aba em foco. */
function useRoots(activeProject: string | null): string[] {
  const tree = useApp((s) => s.tree);
  return useMemo(() => {
    const corte = Date.now() - OLD_DAYS * 86_400_000;
    const out: string[] = [];
    const por = (p: string) => {
      // `[pasta-codificada]` é o nome de um projeto cuja conversa não tem `cwd`: não é caminho.
      if (!p.startsWith("[") && !out.some((o) => samePath(o, p))) out.push(p);
    };
    for (const acc of tree) {
      for (const p of acc.projects) {
        const quando = parseMs(p.updated);
        if (!isTempProject(p) && (quando == null || quando >= corte)) por(p.path);
      }
    }
    // O projeto em foco entra por último de propósito: assim trocar de aba não muda a lista (e
    // não dispara uma releitura) quando o projeto já estava nela, que é o caso normal.
    if (activeProject) por(activeProject);
    return out;
  }, [tree, activeProject]);
}

export function SourceControl() {
  const hidden = useUi((s) => s.scmHidden);
  const repos = useGit((s) => s.repos);
  const loading = useGit((s) => s.loading);
  const loaded = useGit((s) => s.loaded);
  const width = useGit((s) => s.width);
  const ocultos = useGit((s) => s.hidden);
  const extras = useGit((s) => s.extraRoots);
  const recolhidos = useGit((s) => s.collapsed);
  const graphOpen = useGit((s) => s.graphOpen);
  const selected = useGit((s) => s.selected);
  const grupos = useGit((s) => s.groups);
  const treeLoaded = useApp((s) => s.treeLoaded);
  const { setRoots, reload, setWidth, addRoot, removeRoot, setHidden, toggleCollapsed, setGraph, act, addGroup } = useGit.getState();
  /** Grupo com o nome em edição (o recém-criado já nasce assim). */
  const [editando, setEditando] = useState<string | null>(null);

  // Projeto da aba em foco: o repositório dele sobe para o topo.
  const activeProject = useApp((s) => {
    const t = s.tabs.find((x) => x.id === s.active);
    return t && (t.kind.kind === "chat" || t.kind.kind === "agents") ? t.kind.target.project : null;
  });
  // Quantas abas estão gerando: quando o número cai, uma resposta terminou.
  const gerando = useApp((s) => s.busy.size);

  const [query, setQuery] = useState("");
  const [menu, setMenu] = useState<HTMLElement | null>(null);
  const [branches, setBranches] = useState<RepoStatus | null>(null);
  const [worktrees, setWorktrees] = useState<RepoStatus | null>(null);
  const [diff, setDiff] = useState<DiffTarget | null>(null);

  const roots = useRoots(activeProject);
  const chave = roots.join("\n");
  useEffect(() => {
    // Antes da árvore de conversas carregar a lista viria vazia e piscaria "nenhum repositório".
    if (treeLoaded) setRoots(roots);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [chave, treeLoaded]);

  useEffect(() => iniciarExecucoes(), []);

  // Releitura ao voltar o foco, de tempos em tempos e ao fim de uma resposta do Claude.
  const ultima = useRef(0);
  useEffect(() => {
    if (hidden) return;
    const reler = () => {
      if (document.hidden || Date.now() - ultima.current < 3000) return;
      ultima.current = Date.now();
      void useGit.getState().reload();
    };
    window.addEventListener("focus", reler);
    const t = setInterval(reler, POLL_MS);
    return () => {
      window.removeEventListener("focus", reler);
      clearInterval(t);
    };
  }, [hidden]);
  const antes = useRef(gerando);
  useEffect(() => {
    if (gerando < antes.current) void useGit.getState().reload();
    antes.current = gerando;
  }, [gerando]);

  const q = query.trim().toLowerCase();
  const ativoDe = (r: RepoStatus) => !!activeProject && (insidePath(activeProject, r.path) || insidePath(r.path, activeProject));
  const visiveis = useMemo(() => {
    const lista = repos.filter((r) => !ocultos.some((h) => samePath(h, r.path))).filter((r) => !q || r.name.toLowerCase().includes(q) || (r.branch ?? "").toLowerCase().includes(q));
    // Ordenação estável: só o repositório em foco sobe; o resto fica na ordem de recência dos projetos.
    return [...lista].sort((a, b) => Number(ativoDe(b)) - Number(ativoDe(a)));
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [repos, ocultos, q, activeProject]);

  const emGrupo = (p: string) => grupos.some((g) => g.repos.some((x) => samePath(x, p)));
  const semGrupo = visiveis.filter((r) => !emGrupo(r.path));
  const card = (r: RepoStatus, grupo: string | null) => (
    <RepoCard key={r.path} repo={r} grupo={grupo} active={ativoDe(r)} onBranches={setBranches} onWorktrees={setWorktrees} onDiff={setDiff} />
  );
  const novoGrupo = () => setEditando(addGroup("Novo grupo"));

  const doGrafo = visiveis.find((r) => selected && samePath(r.path, selected)) ?? visiveis.find(ativoDe) ?? visiveis[0] ?? null;
  const escondidos = repos.filter((r) => ocultos.some((h) => samePath(h, r.path)));
  const todosRecolhidos = visiveis.length > 0 && visiveis.every((r) => recolhidos.includes(r.path));

  const adicionarPasta = async () => {
    try {
      const f = await api.pickFolder(activeProject);
      if (f) addRoot(f.path);
    } catch (e) {
      fail("Adicionar pasta", e);
    }
  };

  const buscarTodos = async () => {
    const com = visiveis.filter((r) => r.has_remote && !r.error);
    if (com.length === 0) return void toast.message("Nenhum repositório com remoto.");
    const feitos = await Promise.all(com.map((r) => act(r.path, "Buscar", () => gitApi.remote(r.path, "fetch"))));
    const ok = feitos.filter(Boolean).length;
    if (ok > 0) toast.success(`${ok} repositório(s) atualizados com o remoto.`);
  };

  const itensMenu: MenuEntry[] = [
    { label: "Adicionar pasta…", icon: FolderPlus, onSelect: () => void adicionarPasta() },
    { label: "Novo grupo", icon: Layers, onSelect: novoGrupo },
    { label: "Buscar do remoto em todos (fetch)", icon: CloudDownload, onSelect: () => void buscarTodos() },
    {
      label: todosRecolhidos ? "Expandir todos" : "Recolher todos",
      icon: todosRecolhidos ? UnfoldVertical : FoldVertical,
      onSelect: () => visiveis.filter((r) => recolhidos.includes(r.path) === todosRecolhidos).forEach((r) => toggleCollapsed(r.path)),
    },
    ...(escondidos.length > 0 ? (["sep", ...escondidos.map((r): MenuEntry => ({ label: `Mostrar ${r.name}`, icon: Eye, onSelect: () => setHidden(r.path, false) }))] as MenuEntry[]) : []),
    ...(extras.length > 0 ? (["sep", ...extras.map((p): MenuEntry => ({ label: `Tirar a pasta ${baseName(p)}`, icon: FolderMinus, onSelect: () => removeRoot(p) }))] as MenuEntry[]) : []),
  ];

  /** Arrastar a borda direita muda a largura do painel. */
  const arrastar = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    e.preventDefault();
    const [x0, w0] = [e.clientX, width];
    const mover = (m: PointerEvent) => setWidth(w0 + (m.clientX - x0));
    const soltar = () => {
      window.removeEventListener("pointermove", mover);
      window.removeEventListener("pointerup", soltar);
    };
    window.addEventListener("pointermove", mover);
    window.addEventListener("pointerup", soltar);
  };

  return (
    <aside className={cn("glass-chrome relative z-20 min-h-0 max-w-[46vw] shrink-0 flex-col border-r border-line", hidden ? "hidden" : "flex")} style={{ width }} aria-label="Controle de código (git)">
      <div onPointerDown={arrastar} onDoubleClick={() => setWidth(372)} className="absolute top-0 -right-[3px] bottom-0 z-10 w-[6px] cursor-ew-resize" aria-hidden />

      <div className="flex h-9 shrink-0 items-center gap-0.5 pr-1.5 pl-3">
        <h2 className="ellipsis min-w-0 flex-1 text-xs font-semibold tracking-wide text-fg-2 uppercase">Controle de código</h2>
        <Tooltip content="Adicionar uma pasta (com um ou vários repositórios dentro)">
          <IconButton icon={FolderPlus} label="Adicionar pasta" size={26} onClick={() => void adicionarPasta()} />
        </Tooltip>
        <Tooltip content="Novo grupo — arraste a linha de um repositório para dentro dele">
          <IconButton icon={Layers} label="Novo grupo" size={26} onClick={novoGrupo} />
        </Tooltip>
        <Tooltip content="Atualizar o estado de todos">
          <IconButton icon={RefreshCw} label="Atualizar todos" size={26} onClick={() => void reload()} className={cn(loading && "[&>svg]:animate-spin")} />
        </Tooltip>
        <IconButton icon={Ellipsis} label="Mais ações" size={26} onClick={(e) => setMenu(menu ? null : e.currentTarget)} />
        <Menu open={!!menu} anchor={menu} onClose={() => setMenu(null)} items={itensMenu} label="Controle de código" width={280} />
      </div>

      {repos.length >= FILTER_FROM && (
        <div className="shrink-0 px-2.5 pb-2">
          <SearchInput value={query} onChange={setQuery} placeholder="Filtrar repositórios ou branches" />
        </div>
      )}

      <div className="min-h-0 flex-1 overflow-x-hidden overflow-y-auto border-t border-line-faint">
        {!loaded && <SkeletonRows rows={8} className="px-3 pt-3" />}
        {loaded &&
          grupos.map((g) => {
            // Na ordem do grupo; com filtro, grupo sem nenhum resultado some.
            const dele = g.repos.map((p) => visiveis.find((r) => samePath(r.path, p))).filter((r): r is RepoStatus => !!r);
            if (q && dele.length === 0) return null;
            return (
              <GrupoSecao key={g.id} grupo={g} total={dele.length} editando={editando === g.id} onEditar={(v) => setEditando(v ? g.id : null)}>
                {dele.map((r) => card(r, g.id))}
              </GrupoSecao>
            );
          })}
        {loaded && grupos.length > 0 && <SemGrupo total={semGrupo.length} />}
        {loaded && semGrupo.map((r) => card(r, null))}
        {loaded && visiveis.length === 0 && (
          <EmptyState
            plain
            icon={FolderGit2}
            title={q ? "Nada encontrado" : "Nenhum repositório git"}
            description={
              q
                ? `Nenhum repositório ou branch casa com “${query}”.`
                : escondidos.length > 0
                  ? "Todos os repositórios estão ocultos. Reexiba pelo menu “…” aqui em cima."
                  : "As pastas das suas conversas não são repositórios git. Adicione uma pasta: se ela tiver vários repositórios dentro, todos aparecem."
            }
            action={
              !q && (
                <button type="button" onClick={() => void adicionarPasta()} className="cursor-pointer rounded-md border border-line-strong bg-surface-3 px-3 py-1.5 text-sm text-fg hover:bg-surface-4">
                  Adicionar pasta
                </button>
              )
            }
            className="py-8"
          />
        )}
      </div>

      {/* ---- grafo ---- */}
      {doGrafo && (
        <div className={cn("flex min-h-0 shrink-0 flex-col border-t border-line", graphOpen && "h-[40%]")}>
          <div className="flex h-8 shrink-0 items-center gap-1 pr-1.5 pl-1.5">
            <button type="button" aria-expanded={graphOpen} onClick={() => setGraph({ open: !graphOpen })} className="flex min-w-0 flex-1 cursor-pointer items-center gap-1.5 rounded-sm py-1 pl-0.5 text-left hover:bg-row-hover">
              <ChevronRight size={13} className={cn("shrink-0 text-muted transition-transform", graphOpen && "rotate-90")} />
              <GitGraph size={13} className="shrink-0 text-muted" />
              <span className="text-xs font-semibold tracking-wide text-fg-2 uppercase">Grafo</span>
              <span className="ellipsis text-xs text-muted">{doGrafo.name}</span>
            </button>
            {graphOpen && <GraphActions repo={doGrafo} />}
          </div>
          {graphOpen && <Graph key={doGrafo.path} repo={doGrafo} />}
        </div>
      )}

      <BranchDialog
        repo={branches}
        onClose={() => setBranches(null)}
        onWorktrees={(r) => {
          setBranches(null);
          setWorktrees(r);
        }}
      />
      <WorktreeDialog repo={worktrees} onClose={() => setWorktrees(null)} />
      <DiffDialog target={diff} onClose={() => setDiff(null)} />
    </aside>
  );
}
