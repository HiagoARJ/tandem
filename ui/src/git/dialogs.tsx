/**
 * Diálogos do painel de git: seletor de **branches**, **worktrees**, **diff** de um arquivo e
 * detalhe de um **commit**.
 *
 * O HTML dos diffs vem pronto e já escapado do backend (`commands/chat/diff.rs`, o mesmo dos
 * cards de edição do chat), por isso entra com `dangerouslySetInnerHTML` e usa as classes
 * `.diff` de `chat/chat.css`.
 */

import {
  Check,
  CloudOff,
  Copy,
  FolderGit2,
  FolderOpen,
  GitBranch,
  GitBranchPlus,
  GitCommitHorizontal,
  GitMerge,
  MessageSquarePlus,
  Pencil,
  Plus,
  Trash2,
} from "lucide-react";
import { useCallback, useEffect, useMemo, useState } from "react";
import { toast } from "sonner";
import { cn } from "../lib/cn";
import { baseName, fullTime, relTime } from "../lib/format";
import { api, errMsg } from "../lib/tauri";
import { fail, useApp } from "../stores/app";
import { Badge } from "../components/Badge";
import { Button, IconButton } from "../components/Button";
import { ErrorBox, SkeletonRows } from "../components/Glass";
import { Menu, type MenuEntry } from "../components/Menu";
import { ConfirmModal, Modal } from "../components/Modal";
import { Checkbox, Field, SearchInput, TextInput } from "../components/controls";
import { Tooltip } from "../components/Tooltip";
import { gitApi } from "./api";
import { useGit } from "./store";
import { samePath, type Branch, type Change, type Commit, type CommitDetail, type RepoStatus, type Worktree } from "./types";
import "../chat/chat.css";

/** Abre uma conversa nova na pasta (um repositório ou uma worktree), na conta que as regras indicam. */
export async function openChatAt(path: string): Promise<void> {
  try {
    const p = await api.openFolder(path, null);
    useApp.getState().open({ kind: "chat", target: { account: p.account, project: p.path, session: null } });
  } catch (e) {
    fail("Nova conversa", e);
  }
}

/** `ahead 1, behind 2` -> `↑1 ↓2`; `gone` -> aviso de que a remota sumiu. */
function trackLabel(track: string): string {
  if (!track) return "";
  if (track === "gone") return "remota apagada";
  const a = /ahead (\d+)/.exec(track)?.[1];
  const b = /behind (\d+)/.exec(track)?.[1];
  return [b && `↓${b}`, a && `↑${a}`].filter(Boolean).join(" ");
}

/* =============================================================================================
   Diff de um arquivo
   ============================================================================================= */

export interface DiffTarget {
  repo: string;
  change: Change;
  staged: boolean;
}

export function DiffDialog({ target, onClose }: { target: DiffTarget | null; onClose: () => void }) {
  const [html, setHtml] = useState<string | null>(null);
  const [erro, setErro] = useState<string | null>(null);

  useEffect(() => {
    if (!target) return;
    let vivo = true;
    setHtml(null);
    setErro(null);
    gitApi
      .diff(target.repo, target.change.path, { staged: target.staged, untracked: target.change.untracked })
      .then((h) => vivo && setHtml(h))
      .catch((e) => vivo && setErro(errMsg(e)));
    return () => {
      vivo = false;
    };
  }, [target]);

  return (
    <Modal
      open={!!target}
      onClose={onClose}
      width={980}
      title={target ? baseName(target.change.path) : ""}
      description={
        target && (
          <span className="font-mono text-xs">
            {target.change.orig ? `${target.change.orig} → ` : ""}
            {target.change.path}
            <span className="ml-2 font-sans text-muted">{target.staged ? "preparado · índice x último commit" : target.change.untracked ? "arquivo novo" : "pasta de trabalho x índice"}</span>
          </span>
        )
      }
    >
      {erro ? <ErrorBox>{erro}</ErrorBox> : html == null ? <SkeletonRows rows={8} /> : <div className="git-diff" dangerouslySetInnerHTML={{ __html: html }} />}
    </Modal>
  );
}

/* =============================================================================================
   Detalhe de um commit
   ============================================================================================= */

export function CommitDialog({ repo, commit, onClose }: { repo: string | null; commit: Commit | null; onClose: () => void }) {
  const [detalhe, setDetalhe] = useState<CommitDetail | null>(null);
  const [erro, setErro] = useState<string | null>(null);

  useEffect(() => {
    if (!repo || !commit) return;
    let vivo = true;
    setDetalhe(null);
    setErro(null);
    gitApi
      .show(repo, commit.hash)
      .then((d) => vivo && setDetalhe(d))
      .catch((e) => vivo && setErro(errMsg(e)));
    return () => {
      vivo = false;
    };
  }, [repo, commit]);

  const copiar = () => {
    if (!commit) return;
    void navigator.clipboard.writeText(commit.hash).then(() => toast.success("Hash copiado."));
  };

  return (
    <Modal
      open={!!commit}
      onClose={onClose}
      width={980}
      icon={GitCommitHorizontal}
      title={commit?.subject ?? ""}
      description={
        commit && (
          <span className="flex flex-wrap items-center gap-x-2 gap-y-1">
            <span>{commit.author}</span>
            <span className="text-muted">{fullTime(commit.date)}</span>
            <Tooltip content="Copiar o hash completo">
              <button type="button" onClick={copiar} className="flex cursor-pointer items-center gap-1 rounded-xs px-1 font-mono text-xs text-accent-text hover:bg-row-hover">
                {commit.hash.slice(0, 10)}
                <Copy size={11} />
              </button>
            </Tooltip>
          </span>
        )
      }
    >
      {erro ? (
        <ErrorBox>{erro}</ErrorBox>
      ) : !detalhe ? (
        <SkeletonRows rows={8} />
      ) : (
        <div className="flex flex-col gap-3">
          {detalhe.message.includes("\n") && <pre className="rounded-md border border-line bg-surface-2 px-3 py-2 font-mono text-xs whitespace-pre-wrap text-fg-2 select-text">{detalhe.message}</pre>}
          {detalhe.html ? <div className="git-diff flex flex-col gap-3" dangerouslySetInnerHTML={{ __html: detalhe.html }} /> : <p className="text-sm text-muted">Este commit não altera arquivos (merge sem conflito).</p>}
        </div>
      )}
    </Modal>
  );
}

/* =============================================================================================
   Branches
   ============================================================================================= */

/** Linha de pedido de nome dentro do seletor (renomear, ou criar a partir de uma branch). */
type Pedido = { kind: "rename" | "from"; branch: Branch };

export function BranchDialog({ repo, onClose, onWorktrees }: { repo: RepoStatus | null; onClose: () => void; onWorktrees: (r: RepoStatus) => void }) {
  const [lista, setLista] = useState<Branch[] | null>(null);
  const [erro, setErro] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [menu, setMenu] = useState<{ at: { x: number; y: number }; branch: Branch } | null>(null);
  const [pedido, setPedido] = useState<Pedido | null>(null);
  const [nome, setNome] = useState("");
  const [apagar, setApagar] = useState<Branch | null>(null);
  const act = useGit((s) => s.act);
  const path = repo?.path ?? null;

  const carregar = useCallback(() => {
    if (!path) return;
    gitApi
      .branches(path)
      .then((b) => {
        setLista(b);
        setErro(null);
      })
      .catch((e) => setErro(errMsg(e)));
  }, [path]);

  useEffect(() => {
    if (!path) return;
    setLista(null);
    setQuery("");
    setPedido(null);
    carregar();
  }, [path, carregar]);

  const q = query.trim().toLowerCase();
  const { locais, remotas } = useMemo(() => {
    const casa = (b: Branch) => !q || b.name.toLowerCase().includes(q);
    const todas = (lista ?? []).filter(casa);
    return { locais: todas.filter((b) => !b.remote), remotas: todas.filter((b) => b.remote) };
  }, [lista, q]);
  const existe = (lista ?? []).some((b) => !b.remote && b.name.toLowerCase() === q);
  const atual = repo?.branch ?? null;

  if (!repo) return <Modal open={false} onClose={onClose} />;

  const trocar = async (b: Branch) => {
    if (b.current) return onClose();
    if (await act(repo.path, `Trocar para ${b.name}`, () => gitApi.checkout(repo.path, b.name, { remote: b.remote }))) {
      // Outra branch = outros scripts, possivelmente.
      void useGit.getState().loadPackages(repo.path, true);
      onClose();
    }
  };

  const criar = async (name: string, from: string | null) => {
    if (await act(repo.path, `Criar branch ${name}`, () => gitApi.createBranch(repo.path, name, from, true))) onClose();
  };

  const confirmarPedido = async () => {
    const n = nome.trim();
    if (!pedido || !n) return;
    if (pedido.kind === "from") return void criar(n, pedido.branch.name);
    if (await act(repo.path, `Renomear ${pedido.branch.name}`, () => gitApi.renameBranch(repo.path, pedido.branch.name, n))) {
      setPedido(null);
      carregar();
    }
  };

  const itens = (b: Branch): MenuEntry[] => {
    const e: MenuEntry[] = [
      { label: b.remote ? "Trocar para (cria a local)" : "Trocar para esta branch", icon: Check, onSelect: () => void trocar(b), disabled: b.current },
      {
        label: "Criar branch a partir desta…",
        icon: GitBranchPlus,
        onSelect: () => {
          setNome("");
          setPedido({ kind: "from", branch: b });
        },
      },
    ];
    if (atual && !b.current) {
      e.push({
        label: `Mesclar em ${atual}`,
        icon: GitMerge,
        onSelect: () => void act(repo.path, `Mesclar ${b.name}`, () => gitApi.merge(repo.path, b.name)).then((ok) => ok && (toast.success(`${b.name} mesclada em ${atual}.`), onClose())),
      });
    }
    if (!b.remote) {
      e.push("sep", {
        label: "Renomear…",
        icon: Pencil,
        onSelect: () => {
          setNome(b.name);
          setPedido({ kind: "rename", branch: b });
        },
      });
      e.push({ label: "Apagar…", icon: Trash2, danger: true, disabled: b.current, onSelect: () => setApagar(b) });
    }
    return e;
  };

  const linha = (b: Branch) => (
    <li key={b.name}>
      <button
        type="button"
        onClick={() => void trocar(b)}
        onContextMenu={(ev) => {
          ev.preventDefault();
          setMenu({ at: { x: ev.clientX, y: ev.clientY }, branch: b });
        }}
        className={cn("group flex w-full cursor-pointer items-center gap-2 rounded-sm px-2 py-1.5 text-left transition-colors hover:bg-row-hover", b.current && "bg-acc-soft")}
      >
        {b.remote ? <CloudOff size={13} className="invisible shrink-0" /> : b.current ? <Check size={13} className="shrink-0 text-ok-text" /> : <GitBranch size={13} className="shrink-0 text-muted" />}
        <span className="min-w-0 flex-1">
          <span className="flex min-w-0 items-center gap-1.5">
            <span className={cn("ellipsis font-mono text-sm", b.current ? "text-fg" : "text-fg-2")}>{b.name}</span>
            {trackLabel(b.track) && <span className={cn("tabular shrink-0 text-2xs", b.track === "gone" ? "text-warn-text" : "text-muted")}>{trackLabel(b.track)}</span>}
            {b.worktree && !b.current && (
              <Badge tone="neutral" title={`Em uso na worktree ${b.worktree}`}>
                worktree
              </Badge>
            )}
          </span>
          <span className="ellipsis block text-2xs text-muted">{b.subject}</span>
        </span>
        <span className="tabular shrink-0 text-2xs text-muted" title={fullTime(b.date)}>
          {relTime(b.date)}
        </span>
      </button>
    </li>
  );

  return (
    <>
      <Modal
        open
        onClose={onClose}
        width={600}
        icon={GitBranch}
        title={`Branches · ${repo.name}`}
        description={atual ? `Atual: ${atual}. Clique para trocar; botão direito para mesclar, renomear ou apagar.` : "O HEAD está solto (sem branch). Escolha uma branch ou crie uma nova."}
        footer={
          <>
            <Button variant="subtle" size="sm" icon={FolderGit2} onClick={() => onWorktrees(repo)} className="mr-auto">
              Worktrees…
            </Button>
            <Button variant="subtle" size="sm" onClick={onClose}>
              Fechar
            </Button>
          </>
        }
      >
        {pedido ? (
          <form
            className="mb-2 flex items-end gap-2"
            onSubmit={(e) => {
              e.preventDefault();
              void confirmarPedido();
            }}
          >
            <Field label={pedido.kind === "rename" ? `Novo nome de ${pedido.branch.name}` : `Nova branch a partir de ${pedido.branch.name}`} className="flex-1">
              <TextInput autoFocus data-autofocus value={nome} onChange={(e) => setNome(e.target.value)} placeholder="feat/minha-branch" className="h-8 font-mono text-sm" />
            </Field>
            <Button size="sm" variant="primary" disabled={!nome.trim()} onClick={() => void confirmarPedido()}>
              {pedido.kind === "rename" ? "Renomear" : "Criar e trocar"}
            </Button>
            <Button size="sm" variant="subtle" onClick={() => setPedido(null)}>
              Cancelar
            </Button>
          </form>
        ) : (
          <SearchInput
            value={query}
            onChange={setQuery}
            placeholder="Buscar ou digitar o nome de uma branch nova"
            className="mb-2"
            onKeyDown={(e) => {
              if (e.key !== "Enter") return;
              const primeiro = locais[0] ?? remotas[0];
              if (q && !existe && !primeiro) void criar(query.trim(), null);
              else if (primeiro) void trocar(primeiro);
            }}
          />
        )}
        {erro && <ErrorBox className="mb-2">{erro}</ErrorBox>}
        {!lista && !erro && <SkeletonRows rows={6} />}
        {lista && (
          <div className="flex flex-col gap-2">
            {q && !existe && !pedido && (
              <button
                type="button"
                onClick={() => void criar(query.trim(), null)}
                className="flex w-full cursor-pointer items-center gap-2 rounded-sm border border-dashed border-line-strong px-2 py-1.5 text-left text-sm text-accent-text hover:bg-row-hover"
              >
                <Plus size={13} className="shrink-0" />
                <span className="ellipsis">
                  Criar a branch <span className="font-mono">{query.trim()}</span> a partir de {atual ?? "HEAD"}
                </span>
              </button>
            )}
            {locais.length > 0 && (
              <section>
                <h3 className="px-2 pb-1 text-2xs font-semibold tracking-wide text-muted uppercase">Locais · {locais.length}</h3>
                <ul className="list-none">
                  {locais.map(linha)}
                </ul>
              </section>
            )}
            {remotas.length > 0 && (
              <section>
                <h3 className="px-2 pb-1 text-2xs font-semibold tracking-wide text-muted uppercase">Remotas · {remotas.length}</h3>
                <ul className="list-none">
                  {remotas.slice(0, 300).map(linha)}
                </ul>
              </section>
            )}
            {locais.length + remotas.length === 0 && !q && <p className="px-2 py-3 text-sm text-muted">Este repositório ainda não tem commits. A primeira branch nasce no primeiro commit.</p>}
          </div>
        )}
      </Modal>
      <Menu open={!!menu} at={menu?.at} onClose={() => setMenu(null)} items={menu ? itens(menu.branch) : []} label={`Branch ${menu?.branch.name ?? ""}`} width={260} />
      <ConfirmModal
        open={!!apagar}
        onClose={() => setApagar(null)}
        variant="danger"
        icon={Trash2}
        title={`Apagar a branch ${apagar?.name ?? ""}?`}
        description="Só a branch local é apagada. Se ela tiver commits que não estão em nenhuma outra branch, eles ficam sem referência."
        confirmLabel="Apagar"
        onConfirm={() => {
          const b = apagar;
          setApagar(null);
          if (!b) return;
          // `-d` recusa branch não mesclada; a confirmação acima já avisou, então vai com `-D`.
          void act(repo.path, `Apagar ${b.name}`, () => gitApi.deleteBranch(repo.path, b.name, true)).then((ok) => ok && carregar());
        }}
      />
    </>
  );
}

/* =============================================================================================
   Worktrees
   ============================================================================================= */

/** Nome de pasta seguro a partir do nome da branch (`feat/x` -> `feat-x`). */
function pastaDe(branch: string): string {
  return branch.trim().replace(/[\\/:*?"<>|\s]+/g, "-").replace(/^-+|-+$/g, "");
}

export function WorktreeDialog({ repo, onClose }: { repo: RepoStatus | null; onClose: () => void }) {
  const [lista, setLista] = useState<Worktree[] | null>(null);
  const [branches, setBranches] = useState<Branch[]>([]);
  const [erro, setErro] = useState<string | null>(null);
  const [branch, setBranch] = useState("");
  const [nova, setNova] = useState(true);
  const [pasta, setPasta] = useState("");
  /** O usuário mexeu na pasta: a sugestão para de acompanhar o nome da branch. */
  const [pastaManual, setPastaManual] = useState(false);
  const [ocupado, setOcupado] = useState(false);
  const [remover, setRemover] = useState<Worktree | null>(null);
  /** Repositório principal: as worktrees são criadas ao lado dele, não dentro de outra worktree. */
  const principal = repo ? (repo.worktree_of ?? repo.path) : null;

  useEffect(() => {
    if (!principal) return;
    setLista(null);
    setErro(null);
    setBranch("");
    setNova(true);
    setPastaManual(false);
    gitApi.worktrees(principal).then(setLista).catch((e) => setErro(errMsg(e)));
    gitApi.branches(principal).then(setBranches).catch(() => setBranches([]));
  }, [principal]);

  // Sugestão de pasta: `<repositório>.worktrees\<branch>`, ao lado do repositório (padrão do VS Code).
  useEffect(() => {
    if (!principal || pastaManual) return;
    setPasta(branch.trim() ? `${principal}.worktrees\\${pastaDe(branch)}` : "");
  }, [principal, branch, pastaManual]);

  if (!repo || !principal) return <Modal open={false} onClose={onClose} />;

  const locais = branches.filter((b) => !b.remote);
  const jaExiste = locais.some((b) => b.name === branch.trim());

  const criar = async () => {
    if (ocupado || !branch.trim() || !pasta.trim()) return;
    setOcupado(true);
    try {
      setLista(await gitApi.worktreeAdd(principal, pasta.trim(), branch.trim(), nova && !jaExiste, null));
      toast.success(`Worktree criada em ${pasta.trim()}.`);
      setBranch("");
      setPastaManual(false);
      void useGit.getState().reload();
    } catch (e) {
      fail("Criar worktree", e);
    } finally {
      setOcupado(false);
    }
  };

  const tirar = async (w: Worktree, force: boolean) => {
    setOcupado(true);
    try {
      setLista(await gitApi.worktreeRemove(principal, w.path, force));
      toast.success("Worktree removida.");
      void useGit.getState().reload();
    } catch (e) {
      fail("Remover worktree", e);
    } finally {
      setOcupado(false);
    }
  };

  return (
    <>
      <Modal
        open
        onClose={onClose}
        width={680}
        icon={FolderGit2}
        title={`Worktrees · ${baseName(principal)}`}
        description="Uma worktree é outra pasta do mesmo repositório, com outra branch. Dá para rodar e conversar em duas branches ao mesmo tempo, sem trocar de branch."
        locked={ocupado}
        footer={
          <Button variant="subtle" size="sm" onClick={onClose} disabled={ocupado}>
            Fechar
          </Button>
        }
      >
        {erro && <ErrorBox className="mb-2">{erro}</ErrorBox>}
        {!lista && !erro && <SkeletonRows rows={3} />}
        {lista && (
          <ul className="mb-4 flex list-none flex-col gap-1">
            {lista.map((w) => (
              <li key={w.path} className="group flex items-center gap-2 rounded-md border border-line bg-surface-2 px-2.5 py-1.5">
                <FolderGit2 size={15} className="shrink-0 text-muted" />
                <div className="min-w-0 flex-1">
                  <div className="flex min-w-0 items-center gap-1.5">
                    <span className="ellipsis font-mono text-sm text-fg">{w.branch ?? (w.detached ? `HEAD solto · ${w.head ?? ""}` : "—")}</span>
                    {w.main && <Badge tone="neutral">principal</Badge>}
                    {samePath(w.path, repo.path) && <Badge tone="accent">esta</Badge>}
                    {w.locked && <Badge tone="warn">travada</Badge>}
                    {w.prunable && (
                      <Badge tone="danger" title="A pasta não existe mais no disco">
                        pasta sumiu
                      </Badge>
                    )}
                  </div>
                  <div className="ellipsis text-2xs text-muted" title={w.path}>
                    {w.path}
                  </div>
                </div>
                <Tooltip content="Nova conversa nesta pasta">
                  <IconButton icon={MessageSquarePlus} label="Nova conversa nesta pasta" size={26} onClick={() => (onClose(), void openChatAt(w.path))} />
                </Tooltip>
                <Tooltip content="Abrir no Explorer">
                  <IconButton icon={FolderOpen} label="Abrir no Explorer" size={26} onClick={() => void api.revealPath(w.path).catch((e) => fail("Explorer", e))} />
                </Tooltip>
                {!w.main && (
                  <Tooltip content="Remover a worktree (a branch fica)">
                    <IconButton icon={Trash2} label="Remover a worktree" size={26} tone="danger" onClick={() => setRemover(w)} />
                  </Tooltip>
                )}
              </li>
            ))}
          </ul>
        )}

        <form
          className="flex flex-col gap-2.5 rounded-md border border-line p-3"
          onSubmit={(e) => {
            e.preventDefault();
            void criar();
          }}
        >
          <h3 className="text-sm font-semibold text-fg">Nova worktree</h3>
          <Field label="Branch" hint={jaExiste ? "A branch já existe: a worktree vai usá-la." : nova ? `Branch nova, a partir de ${repo.branch ?? "HEAD"}.` : "Escolha uma branch que exista."}>
            <TextInput value={branch} onChange={(e) => setBranch(e.target.value)} list="tandem-wt-branches" placeholder="feat/minha-branch" className="h-8 font-mono text-sm" />
            <datalist id="tandem-wt-branches">
              {locais.map((b) => (
                <option key={b.name} value={b.name} />
              ))}
            </datalist>
          </Field>
          <Checkbox checked={nova && !jaExiste} disabled={jaExiste} onChange={setNova} label="Criar a branch (se ainda não existir)" />
          <Field label="Pasta">
            <TextInput
              value={pasta}
              onChange={(e) => {
                setPasta(e.target.value);
                setPastaManual(true);
              }}
              placeholder="C:\projetos\repo.worktrees\feat-x"
              className="h-8 font-mono text-sm"
            />
          </Field>
          <div className="flex justify-end">
            <Button variant="primary" size="sm" icon={Plus} loading={ocupado} disabled={!branch.trim() || !pasta.trim()} onClick={() => void criar()}>
              Criar worktree
            </Button>
          </div>
        </form>
      </Modal>
      <ConfirmModal
        open={!!remover}
        onClose={() => setRemover(null)}
        variant="danger"
        icon={Trash2}
        title="Remover esta worktree?"
        description={
          <>
            A pasta <span className="font-mono">{remover?.path}</span> é apagada do disco, com as mudanças não commitadas que estiverem nela. A branch e os commits continuam no repositório.
          </>
        }
        confirmLabel="Remover"
        onConfirm={() => {
          const w = remover;
          setRemover(null);
          if (w) void tirar(w, true);
        }}
      />
    </>
  );
}
