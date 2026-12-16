/**
 * "Arquivos" no cabeçalho do chat: as pastas de contexto da sessão — o scratchpad, as imagens
 * coladas, a saída de comandos em segundo plano, a pasta da sessão na conta (sub-agentes,
 * resultados de ferramentas) e a memória do projeto (backend: `commands/context.rs`).
 *
 * Abre ao passar o mouse (e no clique, para o teclado), e relê o disco a cada abertura: o Claude
 * cria arquivos ali durante a conversa. Clicar num arquivo abre o visualizador do Tandem numa aba
 * (`viewer/FilePage.tsx`); o ícone ao lado mostra o arquivo no Explorer. Abrir no programa padrão
 * nunca executa script: `.py`, `.ps1` e afins só aparecem selecionados no Explorer.
 */

import { AnimatePresence, motion } from "motion/react";
import {
  Bot,
  Brain,
  File,
  FileCode,
  FileImage,
  FileJson,
  FileSpreadsheet,
  FileText,
  FolderOpen,
  Image,
  NotebookPen,
  RefreshCw,
  SquareTerminal,
  type LucideIcon,
} from "lucide-react";
import { useCallback, useEffect, useRef, useState } from "react";
import { cn } from "../lib/cn";
import { ageMs, formatBytes } from "../lib/format";
import { slide } from "../lib/motion";
import { api, invoke } from "../lib/tauri";
import { fail, useApp } from "../stores/app";
import { IconButton } from "../components/Button";
import { Tooltip } from "../components/Tooltip";

interface ContextFile {
  name: string;
  rel: string;
  path: string;
  size: number;
  modified_ms: number;
  executable: boolean;
}

interface ContextDir {
  kind: string;
  label: string;
  path: string;
  files: ContextFile[];
  total: number;
}

const contextApi = {
  dirs: (cwd: string, session_id: string, transcript: string | null) => invoke<ContextDir[]>("context_dirs", { cwd, session_id, transcript }),
  open: (path: string, reveal = false) => invoke<void>("context_open", { path, reveal }),
};

/** Arquivos mostrados por pasta antes do "ver todos". */
const VISIVEIS = 6;

const ICONE_PASTA: Record<string, LucideIcon> = {
  scratchpad: NotebookPen,
  images: Image,
  tasks: SquareTerminal,
  session: Bot,
  memory: Brain,
};

function iconeArquivo(nome: string): LucideIcon {
  const ext = nome.split(".").pop()?.toLowerCase() ?? "";
  if (["png", "jpg", "jpeg", "gif", "webp", "svg", "bmp", "ico"].includes(ext)) return FileImage;
  if (["json", "jsonl"].includes(ext)) return FileJson;
  if (["csv", "tsv", "xlsx", "xls", "ods"].includes(ext)) return FileSpreadsheet;
  if (["py", "js", "ts", "tsx", "rs", "ps1", "sh", "bat", "cmd", "sql", "html", "css"].includes(ext)) return FileCode;
  if (["md", "txt", "log", "output", "pdf", "docx"].includes(ext)) return FileText;
  return File;
}

function Pasta({ dir }: { dir: ContextDir }) {
  const [todos, setTodos] = useState(false);
  const Icone = ICONE_PASTA[dir.kind] ?? FolderOpen;
  const arquivos = todos ? dir.files : dir.files.slice(0, VISIVEIS);
  const escondidos = dir.total - arquivos.length;

  return (
    <section className="border-b border-line py-2 last:border-b-0">
      <div className="flex items-center gap-2 px-3">
        <Icone size={13} className="shrink-0 text-accent-text" />
        <span className="min-w-0 flex-1">
          <span className="ellipsis block text-xs font-semibold text-fg">{dir.label}</span>
          <span className="ellipsis block text-2xs text-muted" title={dir.path}>
            {dir.path}
          </span>
        </span>
        <span className="tabular shrink-0 text-2xs text-muted">{dir.total}</span>
        <Tooltip content="Abrir a pasta no Explorer">
          <IconButton icon={FolderOpen} label={`Abrir a pasta ${dir.label}`} size={24} onClick={() => void api.revealPath(dir.path).catch((e) => fail("Abrir a pasta", e))} />
        </Tooltip>
      </div>
      {dir.total === 0 && <p className="px-3 pt-1 pl-8 text-2xs text-muted">Pasta vazia.</p>}
      <ul className="mt-1 list-none">
        {arquivos.map((f) => {
          const I = iconeArquivo(f.name);
          return (
            <li key={f.path} className="group flex items-center gap-1 pr-2 pl-6 hover:bg-row-hover">
              <button
                type="button"
                // Abre no visualizador do Tandem (aba): ler é seguro até para script, que ali é
                // só texto com realce. Abrir no programa padrão fica no Explorer, ao lado.
                onClick={() => useApp.getState().open({ kind: "file", path: f.path, name: f.name })}
                title={`${f.path}\nClique para ver numa aba`}
                className="flex min-w-0 flex-1 cursor-pointer items-center gap-2 py-1 text-left"
              >
                <I size={12} className="shrink-0 text-muted" />
                <span className="ellipsis min-w-0 flex-1 text-xs text-fg-2 group-hover:text-fg">{f.rel}</span>
                <span className="tabular shrink-0 text-2xs text-muted">
                  {formatBytes(f.size)} · {ageMs(f.modified_ms)}
                </span>
              </button>
              <Tooltip content="Mostrar no Explorer">
                <IconButton
                  icon={FolderOpen}
                  label={`Mostrar ${f.name} no Explorer`}
                  size={20}
                  className="opacity-0 group-hover:opacity-100 focus-visible:opacity-100"
                  onClick={() => void contextApi.open(f.path, true).catch((e) => fail("Mostrar no Explorer", e))}
                />
              </Tooltip>
            </li>
          );
        })}
      </ul>
      {/* Primeiro mostra o resto do que já veio; passando disso, a pasta inteira é no Explorer. */}
      {!todos && dir.files.length > VISIVEIS ? (
        <button type="button" onClick={() => setTodos(true)} className="mt-0.5 ml-6 cursor-pointer text-2xs text-accent-text hover:underline">
          ver mais {dir.files.length - VISIVEIS}
        </button>
      ) : (
        escondidos > 0 && (
          <button
            type="button"
            onClick={() => void api.revealPath(dir.path).catch((e) => fail("Abrir a pasta", e))}
            className="mt-0.5 ml-6 cursor-pointer text-2xs text-accent-text hover:underline"
          >
            +{escondidos} — abrir a pasta para ver todos
          </button>
        )
      )}
    </section>
  );
}

export function ContextFolders({ project, sessionId, sessionPath }: { project: string; sessionId: string | null; sessionPath: string | null }) {
  const [dirs, setDirs] = useState<ContextDir[] | null>(null);
  const [aberto, setAberto] = useState(false);
  const [carregando, setCarregando] = useState(false);
  const fechar = useRef<number | undefined>(undefined);
  const abrir = useRef<number | undefined>(undefined);

  const carregar = useCallback(() => {
    if (!sessionId) return;
    setCarregando(true);
    contextApi
      .dirs(project, sessionId, sessionPath)
      .then(setDirs)
      .catch(() => setDirs([]))
      .finally(() => setCarregando(false));
  }, [project, sessionId, sessionPath]);

  // A contagem no botão já vem na primeira pintura da conversa.
  useEffect(carregar, [carregar]);
  useEffect(() => {
    if (aberto) carregar();
  }, [aberto, carregar]);
  useEffect(
    () => () => {
      window.clearTimeout(fechar.current);
      window.clearTimeout(abrir.current);
    },
    [],
  );

  if (!sessionId) return null;
  const total = dirs?.reduce((n, d) => n + d.total, 0) ?? 0;

  // Passar o mouse abre (com um respiro, para não piscar ao atravessar o cabeçalho); sair fecha
  // com folga para o ponteiro chegar ao painel.
  const entrar = () => {
    window.clearTimeout(fechar.current);
    abrir.current = window.setTimeout(() => setAberto(true), 180);
  };
  const sair = () => {
    window.clearTimeout(abrir.current);
    fechar.current = window.setTimeout(() => setAberto(false), 280);
  };

  return (
    <div className="relative" onMouseEnter={entrar} onMouseLeave={sair} onKeyDown={(e) => e.key === "Escape" && setAberto(false)}>
      <button
        type="button"
        aria-expanded={aberto}
        aria-haspopup="dialog"
        onClick={() => setAberto((v) => !v)}
        className={cn(
          "flex h-7 cursor-pointer items-center gap-1.5 rounded-md border border-line px-2 text-xs transition-colors hover:bg-row-hover hover:text-fg",
          aberto ? "bg-row-active text-fg" : "text-fg-2",
        )}
      >
        <FolderOpen size={13} />
        Arquivos
        {total > 0 && <span className="tabular rounded-xs bg-surface-4 px-1 text-2xs text-fg-2">{total}</span>}
      </button>
      <AnimatePresence>
        {aberto && (
          <motion.div
            role="dialog"
            aria-label="Pastas de contexto da sessão"
            initial={{ opacity: 0, y: -4 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -4 }}
            transition={slide}
            // `pt-2` em vez de margem: a faixa entre o botão e o painel continua "dentro" do
            // invólucro, e o mouse não fecha o painel ao atravessá-la.
            className="absolute top-full right-0 z-40 w-[min(460px,90vw)] pt-2"
          >
            <div className="glass-3 max-h-[min(60vh,560px)] overflow-y-auto rounded-lg border border-line shadow-lg">
              <div className="flex items-center gap-2 border-b border-line px-3 py-2">
                <span className="flex-1 text-xs font-semibold text-fg">Pastas de contexto desta sessão</span>
                <Tooltip content="Ler de novo">
                  <IconButton icon={RefreshCw} label="Ler as pastas de novo" size={22} onClick={carregar} className={cn(carregando && "spin-slow")} />
                </Tooltip>
              </div>
              {dirs && dirs.length === 0 && (
                <p className="px-3 py-3 text-xs text-muted">
                  Nenhuma pasta de contexto ainda. O Claude Code cria o scratchpad quando gera arquivos na conversa (imagens, .json, planilhas, scripts).
                </p>
              )}
              {dirs?.map((d) => <Pasta key={d.kind} dir={d} />)}
            </div>
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}
