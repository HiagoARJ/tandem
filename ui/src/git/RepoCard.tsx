/**
 * Um repositório no painel "Controle de código": a linha de título (branch, sincronização,
 * ações) e, aberto, a mensagem de commit, o botão principal, as mudanças e o executor de scripts.
 *
 * O botão principal muda com o estado, como no VS Code:
 * - há mudanças -> **Commit** (sem nada preparado, leva tudo: é o "commit inteligente");
 * - sem mudanças e a branch ainda não existe no remoto -> **Publicar branch**;
 * - sem mudanças e há commits a puxar ou enviar -> **Sincronizar N↓ M↑**.
 *
 * Enquanto uma operação roda no repositório (`busy`), os controles dele travam e a linha mostra
 * o que está acontecendo — um pull demora, e clicar duas vezes não pode disparar dois.
 */

import {
  ArrowDownToLine,
  ArrowUpFromLine,
  Check,
  ChevronDown,
  ChevronRight,
  CloudDownload,
  CloudUpload,
  EyeOff,
  FolderGit2,
  FolderOpen,
  GitBranch,
  GitCommitHorizontal,
  GitFork,
  History,
  Loader2,
  MessageSquarePlus,
  Minus,
  PackageOpen,
  Play,
  Plus,
  RefreshCw,
  Sparkles,
  Square,
  Archive,
  ArchiveRestore,
  Ellipsis,
  TriangleAlert,
  Undo2,
} from "lucide-react";
import { useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { toast } from "sonner";
import { cn } from "../lib/cn";
import { api } from "../lib/tauri";
import { fail } from "../stores/app";
import { Button, IconButton } from "../components/Button";
import { Menu, type MenuEntry } from "../components/Menu";
import { ConfirmModal } from "../components/Modal";
import { Tooltip } from "../components/Tooltip";
import { gitApi } from "./api";
import { openChatAt, type DiffTarget } from "./dialogs";
import { EnvGroup } from "./Env";
import { runningOf, useGit } from "./store";
import { conflicts, insidePath, samePath, staged, unstaged, type Change, type Package, type RemoteOp, type RepoStatus } from "./types";
import { comecarArraste, terminarArraste, useAlvo } from "./Groups";

/** Arquivos mostrados por grupo antes do "mostrar mais". */
const PAGE = 100;

/** Letra e cor do estado de um arquivo, como o VS Code mostra à direita do nome. */
function letra(c: Change, emStaged: boolean): { l: string; cor: string; dica: string } {
  if (c.conflict) return { l: "!", cor: "text-danger-text", dica: "conflito" };
  if (c.untracked) return { l: "U", cor: "text-ok-text", dica: "novo (não rastreado)" };
  const s = emStaged ? c.x : c.y;
  switch (s) {
    case "A":
      return { l: "A", cor: "text-ok-text", dica: "adicionado" };
    case "D":
      return { l: "D", cor: "text-danger-text", dica: "apagado" };
    case "R":
      return { l: "R", cor: "text-info-text", dica: "renomeado" };
    case "C":
      return { l: "C", cor: "text-info-text", dica: "copiado" };
    case "T":
      return { l: "T", cor: "text-warn-text", dica: "tipo alterado" };
    default:
      return { l: "M", cor: "text-warn-text", dica: "modificado" };
  }
}

function partes(path: string): { nome: string; pasta: string } {
  const i = path.replace(/\/$/, "").lastIndexOf("/");
  return i < 0 ? { nome: path, pasta: "" } : { nome: path.slice(i + 1), pasta: path.slice(0, i) };
}

/* =============================================================================================
   Mudanças
   ============================================================================================= */

/** O que o diálogo de confirmação vai descartar. */
interface Descarte {
  titulo: string;
  tracked: string[];
  untracked: string[];
}

function ChangeGroup({
  titulo,
  itens,
  emStaged,
  travado,
  onDiff,
  acoesGrupo,
  acoesLinha,
}: {
  titulo: string;
  itens: Change[];
  emStaged: boolean;
  travado: boolean;
  onDiff: (c: Change) => void;
  acoesGrupo: ReactNode;
  acoesLinha: (c: Change) => ReactNode;
}) {
  const [aberto, setAberto] = useState(true);
  const [tudo, setTudo] = useState(false);
  if (itens.length === 0) return null;
  const visiveis = tudo ? itens : itens.slice(0, PAGE);
  return (
    <div className="mt-1.5">
      <div className="group flex h-6 items-center rounded-sm pr-0.5 hover:bg-row-hover">
        <button type="button" aria-expanded={aberto} onClick={() => setAberto((v) => !v)} className="flex min-w-0 flex-1 cursor-pointer items-center gap-1 text-left text-xs font-semibold text-fg-2">
          <ChevronRight size={12} className={cn("shrink-0 text-muted transition-transform", aberto && "rotate-90")} />
          <span className="ellipsis">{titulo}</span>
        </button>
        <span className={cn("shrink-0 items-center", travado ? "hidden" : "hidden group-focus-within:flex group-hover:flex")}>{acoesGrupo}</span>
        <span className="tabular ml-1 shrink-0 rounded-full bg-surface-3 px-1.5 text-2xs text-fg-2">{itens.length}</span>
      </div>
      {aberto && (
        <ul className="list-none">
          {visiveis.map((c) => {
            const { nome, pasta } = partes(c.path);
            const st = letra(c, emStaged);
            return (
              <li key={c.path} className="group flex h-6 items-center rounded-sm pr-0.5 hover:bg-row-hover">
                <button
                  type="button"
                  onClick={() => onDiff(c)}
                  title={`${c.orig ? `${c.orig} → ` : ""}${c.path}\n${st.dica} · clique para ver o diff`}
                  className="flex min-w-0 flex-1 cursor-pointer items-baseline gap-1.5 pl-[18px] text-left focus-visible:outline-offset-[-2px]"
                >
                  <span className={cn("ellipsis shrink-0 max-w-[70%] text-sm", st.l === "D" ? "text-fg-2 line-through" : "text-fg")}>{nome}</span>
                  <span className="ellipsis min-w-0 flex-1 text-2xs text-muted">{pasta}</span>
                </button>
                <span className={cn("shrink-0 items-center", travado ? "hidden" : "hidden group-focus-within:flex group-hover:flex")}>{acoesLinha(c)}</span>
                <span className={cn("w-4 shrink-0 text-center font-mono text-xs font-semibold", st.cor)} aria-label={st.dica}>
                  {st.l}
                </span>
              </li>
            );
          })}
          {!tudo && itens.length > PAGE && (
            <li>
              <button type="button" onClick={() => setTudo(true)} className="ml-[18px] cursor-pointer rounded-sm px-1 py-0.5 text-xs text-accent-text hover:bg-row-hover">
                {`Mostrar mais ${itens.length - PAGE}`}
              </button>
            </li>
          )}
        </ul>
      )}
    </div>
  );
}

/* =============================================================================================
   Executar um script do package.json
   ============================================================================================= */

/** Scripts que costumam ser "o de rodar o projeto", em ordem de preferência. */
const PREFERIDOS = ["start:dev", "dev", "start", "serve", "watch"];

function RunRow({ repo, packages }: { repo: RepoStatus; packages: Package[] }) {
  const salvo = useGit((s) => s.lastScript[repo.path]);
  const runs = useGit((s) => s.runs);
  const { setLastScript, startRun, stopRun, setActiveRun } = useGit.getState();

  // Valor do seletor: `<pasta do pacote>\n<script>` (a pasta distingue pacotes de um monorepo).
  const opcoes = useMemo(() => packages.flatMap((p) => p.scripts.map((s) => ({ valor: `${p.dir}\n${s.name}`, pkg: p, script: s }))), [packages]);
  const padrao = useMemo(() => {
    const raiz = packages[0];
    const nome = PREFERIDOS.find((n) => raiz?.scripts.some((s) => s.name === n)) ?? raiz?.scripts[0]?.name;
    return raiz && nome ? `${raiz.dir}\n${nome}` : "";
  }, [packages]);
  const valor = salvo && opcoes.some((o) => o.valor === salvo) ? salvo : padrao;
  const escolhido = opcoes.find((o) => o.valor === valor);
  if (!escolhido) return null;

  const rodando = runningOf(runs, escolhido.pkg.dir, escolhido.script.name);
  const linha = `${escolhido.pkg.manager} run ${escolhido.script.name}`;

  return (
    <div className="mt-2 flex items-center gap-1.5">
      <Tooltip content={`Scripts do package.json${packages.length > 1 ? ` (${packages.length} pacotes)` : ""}`}>
        <PackageOpen size={14} className="shrink-0 text-muted" />
      </Tooltip>
      <select
        aria-label="Script a executar"
        value={valor}
        onChange={(e) => {
          const [dir, script] = e.target.value.split("\n");
          if (dir && script) setLastScript(repo.path, dir, script);
        }}
        title={`${linha}\n${escolhido.script.command}`}
        className="h-7 min-w-0 flex-1 cursor-pointer rounded-md border border-line bg-surface-2 px-2 font-mono text-xs text-fg outline-none transition-colors focus:border-accent-text"
      >
        {packages.length === 1
          ? packages[0]!.scripts.map((s) => (
              <option key={s.name} value={`${packages[0]!.dir}\n${s.name}`}>
                {s.name}
              </option>
            ))
          : packages.map((p) => (
              <optgroup key={p.dir} label={`${p.name}${p.rel ? ` · ${p.rel}` : ""} (${p.manager})`}>
                {p.scripts.map((s) => (
                  <option key={s.name} value={`${p.dir}\n${s.name}`}>
                    {s.name}
                  </option>
                ))}
              </optgroup>
            ))}
      </select>
      {rodando ? (
        <>
          <Tooltip content="Ver a saída">
            <button type="button" onClick={() => setActiveRun(rodando.id)} className="flex h-7 shrink-0 cursor-pointer items-center gap-1.5 rounded-md px-1.5 text-xs text-ok-text hover:bg-row-hover">
              <span aria-hidden className="h-[7px] w-[7px] animate-pulse rounded-full bg-ok-text" />
              rodando
            </button>
          </Tooltip>
          <Tooltip content={`Parar ${linha}`}>
            <IconButton icon={Square} label={`Parar ${linha}`} size={28} tone="danger" onClick={() => void stopRun(rodando.id)} />
          </Tooltip>
        </>
      ) : (
        <Tooltip content={`Executar ${linha}${repo.branch ? ` na branch ${repo.branch}` : ""}\n${escolhido.script.command}`}>
          <Button variant="primary" size="sm" icon={Play} aria-label={`Executar ${linha}`} className="h-7 px-2.5" onClick={() => void startRun(escolhido.pkg.dir, escolhido.script.name, escolhido.pkg.manager)}>
            Executar
          </Button>
        </Tooltip>
      )}
    </div>
  );
}

/* =============================================================================================
   Cartão do repositório
   ============================================================================================= */

export function RepoCard({
  repo,
  grupo,
  active,
  onBranches,
  onWorktrees,
  onDiff,
}: {
  repo: RepoStatus;
  /** Grupo onde o card está (`null` = sem grupo): soltar outro repositório aqui o põe nele. */
  grupo: string | null;
  /** É o repositório do projeto da aba em foco. */
  active: boolean;
  onBranches: (r: RepoStatus) => void;
  onWorktrees: (r: RepoStatus) => void;
  onDiff: (t: DiffTarget) => void;
}) {
  const busy = useGit((s) => s.busy[repo.path]);
  const collapsed = useGit((s) => s.collapsed.includes(repo.path));
  const draft = useGit((s) => s.drafts[repo.path] ?? "");
  const packages = useGit((s) => s.packages[repo.path]);
  const temRun = useGit((s) => s.runs.some((r) => r.running && insidePath(r.cwd, repo.path)));
  const { act, toggleCollapsed, setDraft, setHidden, setGraph, loadPackages, refresh } = useGit.getState();
  const [menu, setMenu] = useState<HTMLElement | null>(null);
  const [menuCommit, setMenuCommit] = useState<HTMLElement | null>(null);
  const [descarte, setDescarte] = useState<Descarte | null>(null);
  const [gerando, setGerando] = useState(false);
  const texto = useRef<HTMLTextAreaElement>(null);

  const travado = !!busy;

  // A caixa cresce com o texto (até umas 8 linhas), contando as linhas que quebram por largura.
  useLayoutEffect(() => {
    const el = texto.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.min(el.scrollHeight + 2, 190)}px`;
  }, [draft, collapsed]);
  const prep = useMemo(() => staged(repo), [repo]);
  const soltas = useMemo(() => unstaged(repo), [repo]);
  const conf = useMemo(() => conflicts(repo), [repo]);
  const temMudanca = repo.changes.length > 0;
  const semRemota = !repo.upstream && repo.has_remote && !!repo.branch && !!repo.head;
  const alvo = repo.branch ?? (repo.detached ? (repo.head ?? "HEAD") : "HEAD");

  // Os scripts só são lidos quando o cartão está aberto (um `walk` por repositório não é de graça).
  useEffect(() => {
    if (!collapsed && !repo.error) void loadPackages(repo.path);
  }, [collapsed, repo.error, repo.path, loadPackages]);

  const rede = (op: RemoteOp, rotulo: string) => act(repo.path, rotulo, () => gitApi.remote(repo.path, op));

  const commit = async (o: { then?: "push" | "sync"; amend?: boolean } = {}) => {
    if (!draft.trim() && !o.amend) {
      texto.current?.focus();
      toast.message("Escreva a mensagem do commit.", { description: "Ou use o botão ✨ para a IA escrever a partir das mudanças." });
      return;
    }
    // Nada preparado: o commit leva todas as mudanças, como o VS Code faz.
    const ok = await act(repo.path, o.then === "push" ? "Commit e envio" : o.then === "sync" ? "Commit e sincronização" : "Commit", () =>
      gitApi.commit(repo.path, draft, { amend: o.amend, stageAll: prep.length === 0 && !o.amend, then: o.then ?? null }),
    );
    if (ok) setDraft(repo.path, "");
  };

  const gerar = async () => {
    if (gerando) return;
    setGerando(true);
    try {
      setDraft(repo.path, await gitApi.commitMessage(repo.path));
      texto.current?.focus();
    } catch (e) {
      fail("Mensagem pela IA", e);
    } finally {
      setGerando(false);
    }
  };

  const itensMenu: MenuEntry[] = [
    { label: "Puxar (pull)", icon: ArrowDownToLine, onSelect: () => void rede("pull", "Puxar"), disabled: !repo.upstream },
    { label: "Enviar (push)", icon: ArrowUpFromLine, onSelect: () => void rede("push", "Enviar"), disabled: !repo.has_remote || !repo.branch },
    { label: "Buscar do remoto (fetch)", icon: CloudDownload, onSelect: () => void rede("fetch", "Buscar"), disabled: !repo.has_remote },
    "sep",
    { label: "Guardar as mudanças (stash)", icon: Archive, onSelect: () => void act(repo.path, "Guardar mudanças", () => gitApi.stash(repo.path)), disabled: !temMudanca },
    { label: "Recuperar o último stash", icon: ArchiveRestore, onSelect: () => void act(repo.path, "Recuperar stash", () => gitApi.stashPop(repo.path)) },
    { label: "Desfazer o último commit", icon: Undo2, onSelect: () => void act(repo.path, "Desfazer commit", () => gitApi.undoCommit(repo.path)), disabled: !repo.head },
    "sep",
    { label: "Nova conversa aqui", icon: MessageSquarePlus, onSelect: () => void openChatAt(repo.path) },
    { label: "Abrir a pasta no Explorer", icon: FolderOpen, onSelect: () => void api.revealPath(repo.path).catch((e) => fail("Explorer", e)) },
    { label: "Ocultar este repositório", icon: EyeOff, onSelect: () => setHidden(repo.path, true) },
  ];

  const itensCommit: MenuEntry[] = [
    { label: "Commit", icon: Check, onSelect: () => void commit(), hint: "Ctrl+Enter" },
    { label: "Commit e enviar (push)", icon: ArrowUpFromLine, onSelect: () => void commit({ then: "push" }), disabled: !repo.has_remote },
    { label: "Commit e sincronizar", icon: RefreshCw, onSelect: () => void commit({ then: "sync" }), disabled: !repo.has_remote },
    "sep",
    { label: "Emendar o último commit", icon: GitCommitHorizontal, onSelect: () => void commit({ amend: true }), disabled: !repo.head },
  ];

  const arrastado = useGit((s) => !!s.arrastando && samePath(s.arrastando, repo.path));
  const soltura = useAlvo((path) => {
    if (!samePath(path, repo.path)) useGit.getState().moveToGroup(path, grupo, repo.path);
  });

  const sincLabel = [repo.behind > 0 && `${repo.behind}↓`, repo.ahead > 0 && `${repo.ahead}↑`].filter(Boolean).join(" ");
  const Icone = repo.worktree_of ? GitFork : FolderGit2;

  return (
    <section
      aria-label={`Repositório ${repo.name}`}
      // Soltar outro repositório em cima deste o põe ANTES dele, no mesmo grupo.
      {...soltura.props}
      className={cn(
        "border-b border-line-faint px-1.5 py-1",
        active && "bg-accent-soft/40",
        arrastado && "opacity-50",
        soltura.sobre && "shadow-[inset_0_2px_0_var(--accent-text)]",
      )}
    >
      {/* ---- linha de título (é também a alça para arrastar o repositório entre grupos) ---- */}
      <div className="flex h-7 items-center gap-0.5" draggable onDragStart={(e) => comecarArraste(e, repo.path)} onDragEnd={terminarArraste}>
        <button
          type="button"
          aria-expanded={!collapsed}
          onClick={() => toggleCollapsed(repo.path)}
          title={`${repo.path}${repo.worktree_of ? `\nWorktree de ${repo.worktree_of}` : ""}${active ? "\nRepositório da conversa em foco" : ""}`}
          className="flex min-w-[96px] flex-[1_1_96px] cursor-pointer items-center gap-1.5 rounded-sm py-1 pl-0.5 text-left hover:bg-row-hover focus-visible:outline-offset-[-2px]"
        >
          <ChevronRight size={13} className={cn("shrink-0 text-muted transition-transform", !collapsed && "rotate-90")} />
          <Icone size={14} className={cn("shrink-0", active ? "text-accent-text" : "text-muted")} />
          <span className="ellipsis text-sm font-semibold text-fg">{repo.name}</span>
          {collapsed && temMudanca && <span className="tabular shrink-0 rounded-full bg-surface-3 px-1.5 text-2xs text-fg-2">{repo.changes.length}</span>}
        </button>

        {temRun && (
          <Tooltip content="Há um script rodando neste repositório — clique para ver a saída">
            <button type="button" aria-label="Ver a saída do script em execução" onClick={() => useGit.setState({ dockOpen: true, dockView: "run" })} className="flex h-[22px] w-4 shrink-0 cursor-pointer items-center justify-center">
              <span className="h-[7px] w-[7px] animate-pulse rounded-full bg-ok-text" />
            </button>
          </Tooltip>
        )}

        {!repo.error && (
          <Tooltip content={`${repo.detached ? `HEAD solto em ${repo.head}` : `Branch ${alvo}`}${repo.upstream ? `\nAcompanha ${repo.upstream}` : repo.has_remote ? "\nAinda não publicada no remoto" : "\nSem remoto"}\nClique para trocar ou criar branch`}>
            <button
              type="button"
              onClick={() => onBranches(repo)}
              disabled={travado}
              className="flex h-[22px] max-w-[150px] min-w-[44px] shrink-[20] cursor-pointer items-center gap-1 rounded-sm px-1 text-fg-2 transition-colors hover:bg-row-hover hover:text-fg disabled:cursor-default disabled:opacity-60"
            >
              {repo.detached ? <GitCommitHorizontal size={13} className="shrink-0" /> : <GitBranch size={13} className="shrink-0" />}
              <span className="ellipsis font-mono text-xs">{alvo}</span>
            </button>
          </Tooltip>
        )}

        {!repo.error && (repo.upstream || semRemota) && (
          <Tooltip content={semRemota ? "Publicar a branch no remoto" : `Sincronizar com ${repo.upstream}${sincLabel ? `: ${repo.behind} a puxar, ${repo.ahead} a enviar` : " (em dia)"}`}>
            <button
              type="button"
              disabled={travado}
              aria-label={semRemota ? "Publicar a branch" : "Sincronizar"}
              onClick={() => void (semRemota ? rede("publish", "Publicar branch") : rede("sync", "Sincronizar"))}
              className="tabular flex h-[22px] shrink-0 cursor-pointer items-center gap-1 rounded-sm px-1 text-xs text-fg-2 transition-colors hover:bg-row-hover hover:text-fg disabled:cursor-default disabled:opacity-60"
            >
              {semRemota ? <CloudUpload size={13} /> : <RefreshCw size={12} />}
              {sincLabel}
            </button>
          </Tooltip>
        )}

        {!repo.error && (
          <>
            <IconButton icon={Check} label={`Commit em ${alvo}`} size={22} disabled={travado || !temMudanca} onClick={() => void commit()} />
            <IconButton icon={GitFork} label="Worktrees" size={22} disabled={travado} onClick={() => onWorktrees(repo)} />
            <IconButton icon={History} label="Ver o grafo de commits" size={22} onClick={() => setGraph({ open: true, repo: repo.path })} />
          </>
        )}
        {travado ? (
          <Tooltip content={`${busy}…`}>
            <span className="flex h-[22px] w-[22px] shrink-0 items-center justify-center text-accent-text" role="status" aria-label={`${busy} em andamento`}>
              <Loader2 size={13} className="animate-spin" />
            </span>
          </Tooltip>
        ) : (
          <IconButton icon={RefreshCw} label="Atualizar o estado" size={22} onClick={() => void refresh(repo.path)} />
        )}
        <IconButton icon={Ellipsis} label="Mais ações" size={22} onClick={(e) => setMenu(menu ? null : e.currentTarget)} />
      </div>
      <Menu open={!!menu} anchor={menu} onClose={() => setMenu(null)} items={itensMenu} label={`Repositório ${repo.name}`} width={250} />

      {repo.error && (
        <p className="flex items-start gap-1.5 px-1 pb-1 text-xs text-danger-text">
          <TriangleAlert size={12} className="mt-0.5 shrink-0" />
          <span className="min-w-0 [overflow-wrap:anywhere]">{repo.error}</span>
        </p>
      )}

      {/* ---- corpo ---- */}
      {!collapsed && !repo.error && (
        <div className="pt-0.5 pr-0.5 pb-1.5 pl-[18px]">
          {repo.state && (
            <p className="mb-1.5 flex items-center gap-1.5 rounded-sm bg-warn-soft px-2 py-1 text-xs text-warn-text">
              <TriangleAlert size={12} className="shrink-0" />
              {`${repo.state} em andamento${conf.length ? `: ${conf.length} conflito(s) a resolver` : ": faça o commit para concluir"}`}
            </p>
          )}

          <div className="relative">
            <textarea
              ref={texto}
              value={draft}
              disabled={travado}
              onChange={(e) => setDraft(repo.path, e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && e.ctrlKey) {
                  e.preventDefault();
                  void commit();
                }
              }}
              rows={1}
              placeholder={`Mensagem (Ctrl+Enter faz o commit em "${alvo}")`}
              aria-label={`Mensagem do commit em ${alvo}`}
              className="block w-full resize-none rounded-md border border-line bg-surface-2 py-1.5 pr-8 pl-2.5 text-sm text-fg outline-none transition-colors placeholder:overflow-hidden placeholder:text-ellipsis placeholder:whitespace-nowrap placeholder:text-muted focus:border-accent-text disabled:opacity-60"
            />
            <Tooltip content={gerando ? "A IA está lendo as mudanças…" : "Escrever a mensagem com a IA\n(o Claude da conta desta pasta lê as mudanças)"} className="absolute top-[3px] right-[3px] inline-flex">
              <button
                type="button"
                aria-label="Escrever a mensagem do commit com a IA"
                disabled={gerando || travado || !temMudanca}
                onClick={() => void gerar()}
                className="flex h-6 w-6 cursor-pointer items-center justify-center rounded-sm text-accent-text transition-colors hover:bg-row-hover disabled:cursor-default disabled:text-muted disabled:opacity-60"
              >
                {gerando ? <Loader2 size={14} className="animate-spin" /> : <Sparkles size={14} />}
              </button>
            </Tooltip>
          </div>

          <div className="mt-1.5 flex">
            {temMudanca || (!semRemota && !sincLabel) ? (
              <>
                <Button variant="primary" size="sm" icon={Check} loading={travado} disabled={!temMudanca || conf.length > 0} onClick={() => void commit()} className="h-7 min-w-0 flex-1 rounded-r-none">
                  <span className="ellipsis">{prep.length > 0 ? `Commit (${prep.length} preparado${prep.length === 1 ? "" : "s"})` : "Commit"}</span>
                </Button>
                <Button
                  variant="primary"
                  size="sm"
                  aria-label="Mais opções de commit"
                  disabled={travado || !temMudanca}
                  onClick={(e) => setMenuCommit(menuCommit ? null : e.currentTarget)}
                  className="h-7 rounded-l-none border-l border-l-black/25 px-1.5"
                >
                  <ChevronDown size={14} />
                </Button>
              </>
            ) : semRemota ? (
              <Button variant="primary" size="sm" icon={CloudUpload} loading={travado} onClick={() => void rede("publish", "Publicar branch")} className="h-7 flex-1">
                Publicar branch
              </Button>
            ) : (
              <Button variant="primary" size="sm" icon={RefreshCw} loading={travado} onClick={() => void rede("sync", "Sincronizar")} className="h-7 flex-1">
                {`Sincronizar ${sincLabel}`}
              </Button>
            )}
          </div>
          <Menu open={!!menuCommit} anchor={menuCommit} onClose={() => setMenuCommit(null)} items={itensCommit} label="Opções de commit" width={250} />

          <ChangeGroup
            titulo="Conflitos"
            itens={conf}
            emStaged={false}
            travado={travado}
            onDiff={(c) => onDiff({ repo: repo.path, change: c, staged: false })}
            acoesGrupo={null}
            acoesLinha={(c) => <IconButton icon={Plus} label="Marcar como resolvido (preparar)" size={20} onClick={() => void act(repo.path, "Preparar", () => gitApi.stage(repo.path, [c.path]))} />}
          />
          <ChangeGroup
            titulo="Preparadas"
            itens={prep}
            emStaged
            travado={travado}
            onDiff={(c) => onDiff({ repo: repo.path, change: c, staged: true })}
            acoesGrupo={<IconButton icon={Minus} label="Tirar tudo do preparo" size={20} onClick={() => void act(repo.path, "Tirar do preparo", () => gitApi.unstage(repo.path, []))} />}
            acoesLinha={(c) => <IconButton icon={Minus} label="Tirar do preparo" size={20} onClick={() => void act(repo.path, "Tirar do preparo", () => gitApi.unstage(repo.path, [c.path]))} />}
          />
          <ChangeGroup
            titulo="Mudanças"
            itens={soltas}
            emStaged={false}
            travado={travado}
            onDiff={(c) => onDiff({ repo: repo.path, change: c, staged: false })}
            acoesGrupo={
              <>
                <IconButton
                  icon={Undo2}
                  label="Descartar todas as mudanças"
                  size={20}
                  onClick={() =>
                    setDescarte({
                      titulo: `Descartar ${soltas.length} mudança(s) de ${repo.name}?`,
                      tracked: soltas.filter((c) => !c.untracked).map((c) => c.path),
                      untracked: soltas.filter((c) => c.untracked).map((c) => c.path),
                    })
                  }
                />
                <IconButton icon={Plus} label="Preparar todas" size={20} onClick={() => void act(repo.path, "Preparar", () => gitApi.stage(repo.path, soltas.map((c) => c.path)))} />
              </>
            }
            acoesLinha={(c) => (
              <>
                <IconButton
                  icon={Undo2}
                  label={c.untracked ? "Apagar o arquivo novo" : "Descartar as mudanças"}
                  size={20}
                  onClick={() => setDescarte({ titulo: c.untracked ? `Apagar ${c.path}?` : `Descartar as mudanças de ${c.path}?`, tracked: c.untracked ? [] : [c.path], untracked: c.untracked ? [c.path] : [] })}
                />
                <IconButton icon={Plus} label="Preparar" size={20} onClick={() => void act(repo.path, "Preparar", () => gitApi.stage(repo.path, [c.path]))} />
              </>
            )}
          />
          {repo.truncated && <p className="mt-1 text-2xs text-warn-text">Lista cortada: há mudanças demais (falta um .gitignore?).</p>}

          <EnvGroup repo={repo.path} />

          {packages && packages.length > 0 && <RunRow repo={repo} packages={packages} />}
        </div>
      )}

      <ConfirmModal
        open={!!descarte}
        onClose={() => setDescarte(null)}
        variant="danger"
        icon={Undo2}
        title={descarte?.titulo ?? ""}
        description={
          descarte && descarte.untracked.length > 0
            ? `Não tem volta: ${descarte.untracked.length} arquivo(s) novo(s) são apagados do disco${descarte.tracked.length ? ` e ${descarte.tracked.length} voltam ao último estado preparado` : ""}.`
            : "Não tem volta: os arquivos voltam ao último estado preparado e o que foi escrito depois se perde."
        }
        confirmLabel="Descartar"
        onConfirm={() => {
          const d = descarte;
          setDescarte(null);
          if (d) void act(repo.path, "Descartar", () => gitApi.discard(repo.path, d.tracked, d.untracked));
        }}
      />
    </section>
  );
}
