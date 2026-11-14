/**
 * Grafo de commits do repositório selecionado (a seção "Grafo" no pé do painel de git).
 *
 * O desenho é o clássico de trilhas: cada commit ocupa uma coluna, e cada coluna guarda o hash
 * que ela "espera" encontrar mais abaixo (o pai). Ao chegar num commit:
 * - as colunas que esperavam por ele terminam nele (uma é a dele; as outras são branches que
 *   nasceram dele e se fecham aqui);
 * - o primeiro pai herda a coluna; os outros pais (merge) ganham colunas novas, ou se ligam à
 *   coluna que já esperava por eles.
 *
 * Só os últimos [`LIMITE`] commits são lidos: o grafo é para ver onde se está, não para
 * arqueologia.
 */

import { GitBranchPlus, GitCommitHorizontal, RefreshCw } from "lucide-react";
import { useCallback, useEffect, useMemo, useState } from "react";
import { cn } from "../lib/cn";
import { fullTime, relTime } from "../lib/format";
import { errMsg } from "../lib/tauri";
import { IconButton } from "../components/Button";
import { Menu, type MenuEntry } from "../components/Menu";
import { ConfirmModal } from "../components/Modal";
import { TextInput } from "../components/controls";
import { SkeletonRows } from "../components/Glass";
import { Tooltip } from "../components/Tooltip";
import { toast } from "sonner";
import { gitApi } from "./api";
import { CommitDialog } from "./dialogs";
import { useGit } from "./store";
import type { Commit, RepoStatus } from "./types";

const LIMITE = 150;
/** Altura da linha e largura de cada trilha, em px. */
const H = 24;
const W = 12;
/** Trilhas desenhadas; além disso o grafo é cortado (o texto precisa de espaço). */
const MAX_TRILHAS = 7;

interface Linha {
  commit: Commit;
  col: number;
  /** Colunas que só passam por esta linha. */
  passam: number[];
  /** Colunas de cima que terminam neste commit. */
  chegam: number[];
  /** Colunas de baixo que saem deste commit (os pais). */
  saem: number[];
}

/** Distribui os commits em trilhas. */
function trilhas(commits: Commit[]): Linha[] {
  const cols: (string | null)[] = [];
  const livre = () => {
    const i = cols.indexOf(null);
    return i >= 0 ? i : cols.length;
  };
  return commits.map((commit) => {
    const chegam = cols.flatMap((h, i) => (h === commit.hash ? [i] : []));
    const col = chegam[0] ?? livre();
    for (const i of chegam) cols[i] = null;
    const antes = [...cols];
    const saem: number[] = [];
    commit.parents.forEach((p, n) => {
      let alvo = cols.indexOf(p);
      if (alvo < 0) {
        // O primeiro pai continua na coluna do filho; os outros abrem coluna nova.
        alvo = n === 0 && cols[col] == null ? col : livre();
        cols[alvo] = p;
      }
      saem.push(alvo);
    });
    while (cols.length && cols[cols.length - 1] == null) cols.pop();
    // Passa direto quem já estava na coluna antes e continua nela depois.
    const passam = antes.flatMap((h, i) => (h != null && cols[i] === h ? [i] : []));
    return { commit, col, passam, chegam, saem };
  });
}

const cor = (col: number) => `var(--cat-${(col % 8) + 1})`;
const x = (col: number) => col * W + W / 2;

function Trilhas({ l, largura }: { l: Linha; largura: number }) {
  const meio = H / 2;
  /** Curva suave entre duas colunas, de `y0` a `y1`. */
  const curva = (de: number, para: number, y0: number, y1: number) => (de === para ? `M${x(de)} ${y0}V${y1}` : `M${x(de)} ${y0}C${x(de)} ${(y0 + y1) / 2} ${x(para)} ${(y0 + y1) / 2} ${x(para)} ${y1}`);
  return (
    <svg width={largura} height={H} className="shrink-0" aria-hidden>
      {l.passam.map((c) => (
        <path key={`p${c}`} d={`M${x(c)} 0V${H}`} stroke={cor(c)} strokeWidth={1.5} fill="none" />
      ))}
      {l.chegam.map((c) => (
        <path key={`c${c}`} d={curva(c, l.col, 0, meio)} stroke={cor(c)} strokeWidth={1.5} fill="none" />
      ))}
      {l.saem.map((c) => (
        <path key={`s${c}`} d={curva(l.col, c, meio, H)} stroke={cor(c === l.col ? l.col : c)} strokeWidth={1.5} fill="none" />
      ))}
      <circle cx={x(l.col)} cy={meio} r={l.commit.parents.length > 1 ? 3 : 3.5} fill={l.commit.parents.length > 1 ? "var(--surface-1)" : cor(l.col)} stroke={cor(l.col)} strokeWidth={1.5} />
    </svg>
  );
}

/** Etiqueta de uma decoração (`HEAD -> main`, `origin/main`, `tag: v1`). */
function Ref({ r }: { r: string }) {
  const head = r.startsWith("HEAD");
  const tag = r.startsWith("tag: ");
  const texto = r.replace(/^HEAD -> /, "").replace(/^tag: /, "");
  return (
    <span
      className={cn(
        "ellipsis max-w-[120px] shrink-0 rounded-xs border px-1 font-mono text-[10px] leading-[15px]",
        head ? "border-accent-text/50 bg-accent-soft text-accent-text" : tag ? "border-warn-text/40 text-warn-text" : "border-line-strong text-fg-2",
      )}
      title={r}
    >
      {texto}
    </span>
  );
}

export function Graph({ repo }: { repo: RepoStatus }) {
  const all = useGit((s) => s.graphAll);
  const tick = useGit((s) => s.graphTick);
  const act = useGit((s) => s.act);
  const [commits, setCommits] = useState<Commit[] | null>(null);
  const [erro, setErro] = useState<string | null>(null);
  const [aberto, setAberto] = useState<Commit | null>(null);
  const [menu, setMenu] = useState<{ at: { x: number; y: number }; commit: Commit } | null>(null);
  /** Commit em que o usuário pediu para criar uma branch (abre o diálogo do nome). */
  const [ramo, setRamo] = useState<Commit | null>(null);
  const [nome, setNome] = useState("");

  const carregar = useCallback(() => {
    let vivo = true;
    gitApi
      .log(repo.path, all, LIMITE)
      .then((c) => vivo && (setCommits(c), setErro(null)))
      .catch((e) => vivo && setErro(errMsg(e)));
    return () => {
      vivo = false;
    };
    // O grafo acompanha o repositório: commit novo, troca de branch, pull e push mudam estes campos.
  }, [repo.path, all, tick, repo.head, repo.branch, repo.ahead, repo.behind]);

  useEffect(() => carregar(), [carregar]);

  const linhas = useMemo(() => trilhas(commits ?? []), [commits]);
  const largura = useMemo(() => Math.min(MAX_TRILHAS, Math.max(1, ...linhas.map((l) => Math.max(l.col, ...l.passam, ...l.saem, ...l.chegam) + 1))) * W, [linhas]);

  const criarRamo = () => {
    const [c, n] = [ramo, nome.trim()];
    if (!c || !n) return;
    setRamo(null);
    void act(repo.path, `Criar branch ${n}`, () => gitApi.createBranch(repo.path, n, c.hash, true));
  };

  const itens = (c: Commit): MenuEntry[] => [
    { label: "Ver as mudanças", icon: GitCommitHorizontal, onSelect: () => setAberto(c) },
    { label: "Copiar o hash", onSelect: () => void navigator.clipboard.writeText(c.hash).then(() => toast.success("Hash copiado.")) },
    "sep",
    {
      label: "Criar branch aqui…",
      onSelect: () => {
        setNome("");
        setRamo(c);
      },
    },
    { label: "Ir para este commit (HEAD solto)", onSelect: () => void act(repo.path, "Ir para o commit", () => gitApi.checkout(repo.path, c.hash, { detached: true })) },
  ];

  return (
    <div className="flex min-h-0 flex-1 flex-col">
      {erro && <p className="px-3 py-2 text-xs text-danger-text">{erro}</p>}
      {!commits && !erro && <SkeletonRows rows={5} className="px-3 py-2" />}
      {commits && commits.length === 0 && <p className="px-3 py-3 text-xs text-muted">Nenhum commit ainda neste repositório.</p>}
      <ul className="min-h-0 flex-1 list-none overflow-x-hidden overflow-y-auto pb-1">
        {linhas.map((l) => (
          <li key={l.commit.hash}>
            <button
              type="button"
              onClick={() => setAberto(l.commit)}
              onContextMenu={(e) => {
                e.preventDefault();
                setMenu({ at: { x: e.clientX, y: e.clientY }, commit: l.commit });
              }}
              title={`${l.commit.subject}\n${l.commit.author} · ${fullTime(l.commit.date)}\n${l.commit.hash.slice(0, 10)}`}
              className="flex w-full cursor-pointer items-center gap-1.5 pr-2 pl-2 text-left transition-colors hover:bg-row-hover focus-visible:outline-offset-[-2px]"
              style={{ height: H }}
            >
              <Trilhas l={l} largura={largura} />
              {l.commit.refs.slice(0, 2).map((r) => (
                <Ref key={r} r={r} />
              ))}
              <span className={cn("ellipsis min-w-0 flex-1 text-xs", l.commit.refs.some((r) => r.startsWith("HEAD")) ? "font-semibold text-fg" : "text-fg-2")}>{l.commit.subject}</span>
              <span className="tabular shrink-0 text-2xs text-muted">{relTime(l.commit.date)}</span>
            </button>
          </li>
        ))}
      </ul>
      <Menu open={!!menu} at={menu?.at} onClose={() => setMenu(null)} items={menu ? itens(menu.commit) : []} label="Commit" width={250} />
      <CommitDialog repo={repo.path} commit={aberto} onClose={() => setAberto(null)} />
      <ConfirmModal
        open={!!ramo}
        onClose={() => setRamo(null)}
        icon={GitBranchPlus}
        title="Criar branch neste commit"
        description={ramo ? `${ramo.hash.slice(0, 8)} · ${ramo.subject}` : ""}
        confirmLabel="Criar e trocar"
        confirmDisabled={!nome.trim()}
        onConfirm={criarRamo}
      >
        <TextInput
          data-autofocus
          value={nome}
          onChange={(e) => setNome(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && criarRamo()}
          placeholder="feat/minha-branch"
          aria-label="Nome da branch"
          className="h-8 font-mono text-sm"
        />
      </ConfirmModal>
    </div>
  );
}

/** Controles do cabeçalho da seção do grafo (todas as branches, recarregar). */
export function GraphActions({ repo }: { repo: RepoStatus }) {
  const all = useGit((s) => s.graphAll);
  const setGraph = useGit((s) => s.setGraph);
  const refresh = useGit((s) => s.refresh);
  const recarregar = () => {
    useGit.setState((s) => ({ graphTick: s.graphTick + 1 }));
    void refresh(repo.path);
  };
  return (
    <>
      <Tooltip content={all ? "Mostrando todas as branches — clique para ver só a atual" : "Mostrando a branch atual e a remota dela — clique para ver todas"}>
        <button
          type="button"
          aria-pressed={all}
          onClick={() => setGraph({ all: !all })}
          className={cn("cursor-pointer rounded-xs px-1.5 py-0.5 text-2xs font-medium transition-colors", all ? "bg-accent-soft text-accent-text" : "text-muted hover:bg-row-hover hover:text-fg-2")}
        >
          todas
        </button>
      </Tooltip>
      <IconButton icon={RefreshCw} label="Recarregar o grafo" size={22} onClick={recarregar} />
    </>
  );
}
