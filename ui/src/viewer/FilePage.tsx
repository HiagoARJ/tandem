/**
 * Visualizador de arquivos, numa aba: o que o Claude Code gera durante a conversa (painel
 * "Arquivos" do cabeçalho do chat) abre aqui, como no Office Viewer do VS Code. Backend:
 * `src-tauri/src/commands/viewer.rs`.
 *
 * Um leitor por tipo:
 * - markdown: renderizado como página (o mesmo renderizador do chat), com a opção de ver o código;
 * - HTML: renderizado num `iframe` ISOLADO (`sandbox` vazio: sem script, sem formulário, sem
 *   navegar), também com a opção de ver o código;
 * - imagem: `blob:` com zoom (ajustar à tela / tamanho real);
 * - docx: convertido em página pelo `mammoth`, carregado só quando um docx é aberto;
 * - planilha (xlsx, xls, ods): uma aba por planilha, com letras de coluna e número de linha;
 * - SQLite: as tabelas à esquerda, as linhas em páginas à direita (o banco abre só para leitura);
 * - CSV/TSV: tabela; texto e código: realce de sintaxe;
 * - PDF e binário: o botão de abrir no programa padrão.
 */

import { Database, ExternalLink, FileText, FolderOpen, RefreshCw, Table2 } from "lucide-react";
import { useCallback, useEffect, useMemo, useState, type CSSProperties, type ReactNode } from "react";
import { cn } from "../lib/cn";
import { ageMs, formatBytes } from "../lib/format";
import { errMsg, invoke } from "../lib/tauri";
import { fail } from "../stores/app";
import { Button } from "../components/Button";
import { ErrorBox } from "../components/Glass";
import { Segmented } from "../components/controls";

interface FileInfo {
  name: string;
  path: string;
  size: number;
  modified_ms: number;
  kind: "markdown" | "html" | "image" | "docx" | "sheet" | "csv" | "sqlite" | "text" | "pdf" | "binary";
  lang: string | null;
}
interface Rendered {
  html: string;
  source: string;
  truncated: boolean;
}
interface Sheet {
  name: string;
  rows: string[][];
  total_rows: number;
  total_cols: number;
}
interface DbTable {
  name: string;
  kind: string;
  sql: string;
  count: number | null;
}
interface DbRows {
  columns: string[];
  rows: string[][];
  total: number;
  offset: number;
}

const viewerApi = {
  info: (path: string) => invoke<FileInfo>("file_info", { path }),
  render: (path: string) => invoke<Rendered>("file_render", { path }),
  bytes: (path: string) => invoke<ArrayBuffer>("file_bytes", { path }),
  sheet: (path: string) => invoke<Sheet[]>("file_sheet", { path }),
  dbTables: (path: string) => invoke<DbTable[]>("file_db_tables", { path }),
  dbRows: (path: string, table: string, offset: number) => invoke<DbRows>("file_db_rows", { path, table, offset }),
  open: (path: string, reveal = false) => invoke<void>("context_open", { path, reveal }),
};

/** Linhas por página do SQLite (a mesma do backend). */
const PAGINA_DB = 200;

/**
 * HTML vindo de fora (docx convertido) sem nada que execute: tira `script`, `iframe`, atributos
 * `on*` e links que não sejam http(s), mailto ou âncora. O texto o `mammoth` já escapa.
 */
function sanitizar(html: string): string {
  const doc = new DOMParser().parseFromString(html, "text/html");
  doc.querySelectorAll("script, iframe, object, embed, style, link, meta").forEach((e) => e.remove());
  doc.querySelectorAll("*").forEach((el) => {
    for (const a of [...el.attributes]) {
      if (a.name.startsWith("on")) el.removeAttribute(a.name);
      if ((a.name === "href" || a.name === "src") && !/^(https?:|mailto:|#|data:image\/)/i.test(a.value.trim())) el.removeAttribute(a.name);
    }
  });
  return doc.body.innerHTML;
}

/** CSV/TSV -> linhas (aspas, aspas dobradas e quebra de linha dentro de aspas). */
function parseCsv(texto: string, sep: string): string[][] {
  const linhas: string[][] = [];
  let linha: string[] = [];
  let campo = "";
  let aspas = false;
  for (let i = 0; i < texto.length; i++) {
    const c = texto[i]!;
    if (aspas) {
      if (c === '"' && texto[i + 1] === '"') {
        campo += '"';
        i++;
      } else if (c === '"') aspas = false;
      else campo += c;
    } else if (c === '"') aspas = true;
    else if (c === sep) {
      linha.push(campo);
      campo = "";
    } else if (c === "\n" || c === "\r") {
      if (c === "\r" && texto[i + 1] === "\n") i++;
      linha.push(campo);
      linhas.push(linha);
      linha = [];
      campo = "";
    } else campo += c;
  }
  if (campo || linha.length) linhas.push([...linha, campo]);
  return linhas;
}

/** Letra de coluna de planilha: 0 -> A, 25 -> Z, 26 -> AA. */
function letra(i: number): string {
  let s = "";
  for (let n = i + 1; n > 0; n = Math.floor((n - 1) / 26)) s = String.fromCharCode(65 + ((n - 1) % 26)) + s;
  return s;
}

/** Tabela de dados: cabeçalho fixo ao rolar, número da linha à esquerda. */
function Grade({ cabecalho, linhas, inicio = 1 }: { cabecalho: string[]; linhas: string[][]; inicio?: number }) {
  return (
    <div className="min-h-0 flex-1 overflow-auto rounded-md border border-line bg-surface-1">
      <table className="border-separate border-spacing-0 font-mono text-xs select-text">
        <thead className="sticky top-0 z-[1]">
          <tr>
            <th className="sticky left-0 z-[2] border-r border-b border-line bg-surface-3 px-2 py-1 text-right text-2xs font-normal text-muted">#</th>
            {cabecalho.map((c, i) => (
              <th key={i} className="border-r border-b border-line bg-surface-3 px-2 py-1 text-left font-semibold whitespace-nowrap text-fg-2">
                {c}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {linhas.map((l, i) => (
            <tr key={i} className="hover:bg-row-hover">
              <td className="sticky left-0 border-r border-b border-line-faint bg-surface-2 px-2 py-0.5 text-right text-2xs text-muted">{inicio + i}</td>
              {cabecalho.map((_, j) => (
                <td key={j} className="max-w-[420px] truncate border-r border-b border-line-faint px-2 py-0.5 whitespace-nowrap text-fg" title={l[j]}>
                  {l[j] ?? ""}
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

/* =============================================================================================
   Leitores
   ============================================================================================= */

function LeitorTexto({ path, kind }: { path: string; kind: "markdown" | "html" | "text" | "csv" }) {
  const [r, setR] = useState<Rendered | null>(null);
  const [erro, setErro] = useState<string | null>(null);
  const [vista, setVista] = useState<"pagina" | "codigo">("pagina");
  useEffect(() => {
    viewerApi.render(path).then(setR, (e) => setErro(errMsg(e)));
  }, [path]);
  const csv = useMemo(() => {
    if (kind !== "csv" || !r) return null;
    const primeira = r.source.split(/\r?\n/, 1)[0] ?? "";
    const sep = path.toLowerCase().endsWith(".tsv") ? "\t" : (primeira.match(/;/g)?.length ?? 0) > (primeira.match(/,/g)?.length ?? 0) ? ";" : ",";
    return parseCsv(r.source, sep);
  }, [kind, r, path]);

  if (erro) return <ErrorBox>{erro}</ErrorBox>;
  if (!r) return <p className="text-sm text-muted">Carregando…</p>;
  const temPagina = kind !== "text";
  return (
    <div className="flex min-h-0 flex-1 flex-col gap-2">
      {(temPagina || r.truncated) && (
        <div className="flex shrink-0 items-center gap-3">
          {temPagina && (
            <Segmented
              size="sm"
              ariaLabel="Ver a página ou o código"
              value={vista}
              onChange={setVista}
              options={[
                { value: "pagina", label: kind === "csv" ? "Tabela" : "Página" },
                { value: "codigo", label: "Código" },
              ]}
            />
          )}
          {r.truncated && <span className="text-xs text-warn-text">Arquivo grande: mostrando só os primeiros 2 MB.</span>}
        </div>
      )}
      {vista === "codigo" || kind === "text" ? (
        kind === "text" ? (
          <div className="min-h-0 flex-1 overflow-auto [&_pre.code]:m-0 [&_pre.code]:max-h-none" dangerouslySetInnerHTML={{ __html: r.html }} />
        ) : (
          <pre className="plain m-0 min-h-0 flex-1 overflow-auto">{r.source}</pre>
        )
      ) : kind === "markdown" ? (
        <div className="min-h-0 flex-1 overflow-auto rounded-md border border-line bg-surface-1 px-8 py-6">
          <div className="prose mx-auto max-w-[860px] text-sm" dangerouslySetInnerHTML={{ __html: r.html }} />
        </div>
      ) : kind === "html" ? (
        // `sandbox` vazio: o HTML se desenha, mas não roda script, não envia formulário e não
        // navega a janela. É o que torna seguro abrir uma página gerada pela IA.
        <iframe title="Página HTML" sandbox="" srcDoc={r.source} className="min-h-0 w-full flex-1 rounded-md border border-line bg-white" />
      ) : (
        csv && <Grade cabecalho={csv[0] ?? []} linhas={csv.slice(1, 5001)} />
      )}
    </div>
  );
}

function LeitorImagem({ path, name }: { path: string; name: string }) {
  const [url, setUrl] = useState<string | null>(null);
  const [erro, setErro] = useState<string | null>(null);
  const [real, setReal] = useState(false);
  useEffect(() => {
    let atual: string | null = null;
    viewerApi.bytes(path).then(
      (b) => {
        const tipo = name.toLowerCase().endsWith(".svg") ? "image/svg+xml" : "";
        atual = URL.createObjectURL(new Blob([b], tipo ? { type: tipo } : {}));
        setUrl(atual);
      },
      (e) => setErro(errMsg(e)),
    );
    return () => {
      if (atual) URL.revokeObjectURL(atual);
    };
  }, [path, name]);
  if (erro) return <ErrorBox>{erro}</ErrorBox>;
  if (!url) return <p className="text-sm text-muted">Carregando…</p>;
  return (
    <div className="flex min-h-0 flex-1 flex-col gap-2">
      <div className="shrink-0">
        <Segmented
          size="sm"
          ariaLabel="Zoom"
          value={real ? "real" : "ajustar"}
          onChange={(v) => setReal(v === "real")}
          options={[
            { value: "ajustar", label: "Ajustar à tela" },
            { value: "real", label: "Tamanho real" },
          ]}
        />
      </div>
      {/* Xadrez atrás: imagem com transparência continua legível em qualquer tema. */}
      <div
        className={cn("min-h-0 flex-1 rounded-md border border-line", real ? "overflow-auto" : "flex items-center justify-center overflow-hidden p-4")}
        style={{ background: "repeating-conic-gradient(var(--surface-2) 0% 25%, var(--surface-3) 0% 50%) 50% / 20px 20px" }}
      >
        <img src={url} alt={name} className={real ? "max-w-none" : "max-h-full max-w-full object-contain"} />
      </div>
    </div>
  );
}

/** Cores de papel para a folha do docx, em qualquer tema. */
const FOLHA = {
  color: "#1b1b1f",
  "--text-1": "#1b1b1f",
  "--text-2": "#33333a",
  "--text-3": "#4f4f57",
  "--accent-text": "#1a4fbf",
  "--line": "#d6d6dc",
  "--surface-2": "#f2f2f5",
  "--surface-3": "#e8e8ee",
} as CSSProperties;

function LeitorDocx({ path }: { path: string }) {
  const [html, setHtml] = useState<string | null>(null);
  const [erro, setErro] = useState<string | null>(null);
  useEffect(() => {
    void (async () => {
      try {
        const [bytes, mammoth] = await Promise.all([viewerApi.bytes(path), import("mammoth")]);
        const r = await mammoth.convertToHtml({ arrayBuffer: bytes });
        setHtml(sanitizar(r.value));
      } catch (e) {
        setErro(errMsg(e));
      }
    })();
  }, [path]);
  if (erro) return <ErrorBox>{erro}</ErrorBox>;
  if (html == null) return <p className="text-sm text-muted">Convertendo o documento…</p>;
  return (
    // Folha branca, como o Word: o documento tem as próprias cores e foi feito para papel.
    <div className="min-h-0 flex-1 overflow-auto rounded-md border border-line bg-surface-2 py-6">
      <div
        className="prose mx-auto max-w-[820px] rounded-sm bg-white px-14 py-12 text-sm shadow-lg [&_table]:border-collapse [&_td]:border [&_td]:border-[#ccc] [&_td]:p-1.5"
        // A folha é sempre branca, mas o `.prose` pinta o texto com as cores do TEMA (claras num
        // tema escuro): o texto sumia. As cores passam a ser as de uma folha impressa.
        style={FOLHA}
        dangerouslySetInnerHTML={{ __html: html }}
      />
    </div>
  );
}

function LeitorPlanilha({ path }: { path: string }) {
  const [abas, setAbas] = useState<Sheet[] | null>(null);
  const [erro, setErro] = useState<string | null>(null);
  const [atual, setAtual] = useState(0);
  useEffect(() => {
    viewerApi.sheet(path).then(setAbas, (e) => setErro(errMsg(e)));
  }, [path]);
  if (erro) return <ErrorBox>{erro}</ErrorBox>;
  if (!abas) return <p className="text-sm text-muted">Lendo a planilha…</p>;
  const aba = abas[atual];
  if (!aba) return <p className="text-sm text-muted">A planilha não tem abas.</p>;
  const colunas = Math.max(0, ...aba.rows.map((r) => r.length));
  return (
    <div className="flex min-h-0 flex-1 flex-col gap-2">
      <Grade cabecalho={Array.from({ length: colunas }, (_, i) => letra(i))} linhas={aba.rows} />
      <div className="flex shrink-0 items-center gap-1 overflow-x-auto">
        {abas.map((a, i) => (
          <button
            key={a.name}
            type="button"
            onClick={() => setAtual(i)}
            className={cn("flex h-7 shrink-0 cursor-pointer items-center gap-1.5 rounded-sm px-2.5 text-xs", i === atual ? "bg-row-active text-fg" : "text-muted hover:bg-row-hover")}
          >
            <Table2 size={12} />
            {a.name}
          </button>
        ))}
        <span className="ml-auto shrink-0 text-2xs text-muted">
          {aba.total_rows} linha(s) × {aba.total_cols} coluna(s)
          {(aba.total_rows > aba.rows.length || aba.total_cols > colunas) && " · mostrando o começo"}
        </span>
      </div>
    </div>
  );
}

function LeitorSqlite({ path }: { path: string }) {
  const [tabelas, setTabelas] = useState<DbTable[] | null>(null);
  const [erro, setErro] = useState<string | null>(null);
  const [tabela, setTabela] = useState<string | null>(null);
  const [dados, setDados] = useState<DbRows | null>(null);
  const [verSql, setVerSql] = useState(false);
  useEffect(() => {
    viewerApi.dbTables(path).then((t) => {
      setTabelas(t);
      setTabela((atual) => atual ?? t[0]?.name ?? null);
    }, (e) => setErro(errMsg(e)));
  }, [path]);
  const pagina = useCallback(
    (offset: number) => {
      if (!tabela) return;
      viewerApi.dbRows(path, tabela, offset).then(setDados, (e) => setErro(errMsg(e)));
    },
    [path, tabela],
  );
  useEffect(() => pagina(0), [pagina]);

  if (erro) return <ErrorBox>{erro}</ErrorBox>;
  if (!tabelas) return <p className="text-sm text-muted">Abrindo o banco…</p>;
  if (tabelas.length === 0) return <p className="text-sm text-muted">O banco não tem tabelas.</p>;
  const info = tabelas.find((t) => t.name === tabela);
  return (
    <div className="flex min-h-0 flex-1 gap-3">
      <ul className="w-56 shrink-0 list-none overflow-y-auto rounded-md border border-line bg-surface-1 p-1">
        {tabelas.map((t) => (
          <li key={t.name}>
            <button
              type="button"
              onClick={() => setTabela(t.name)}
              className={cn("flex w-full cursor-pointer items-center gap-2 rounded-sm px-2 py-1.5 text-left text-xs", t.name === tabela ? "bg-row-active text-fg" : "text-fg-2 hover:bg-row-hover")}
            >
              {t.kind === "view" ? <FileText size={12} className="shrink-0 text-muted" /> : <Database size={12} className="shrink-0 text-muted" />}
              <span className="ellipsis min-w-0 flex-1">{t.name}</span>
              <span className="tabular shrink-0 text-2xs text-muted">{t.count ?? "?"}</span>
            </button>
          </li>
        ))}
      </ul>
      <div className="flex min-h-0 min-w-0 flex-1 flex-col gap-2">
        {dados && <Grade cabecalho={dados.columns} linhas={dados.rows} inicio={dados.offset + 1} />}
        {dados && (
          <div className="flex shrink-0 flex-wrap items-center gap-2 text-xs text-muted">
            <Button size="sm" variant="secondary" disabled={dados.offset === 0} onClick={() => pagina(Math.max(0, dados.offset - PAGINA_DB))}>
              Anteriores
            </Button>
            <Button size="sm" variant="secondary" disabled={dados.offset + PAGINA_DB >= dados.total} onClick={() => pagina(dados.offset + PAGINA_DB)}>
              Próximas
            </Button>
            <span className="tabular">
              {dados.total === 0 ? "nenhuma linha" : `${dados.offset + 1}–${Math.min(dados.total, dados.offset + PAGINA_DB)} de ${dados.total}`}
            </span>
            {info?.sql && (
              <button type="button" onClick={() => setVerSql((v) => !v)} className="ml-auto cursor-pointer text-accent-text hover:underline">
                {verSql ? "esconder o esquema" : "ver o esquema"}
              </button>
            )}
          </div>
        )}
        {verSql && info?.sql && <pre className="plain m-0 max-h-48 shrink-0 overflow-auto">{info.sql}</pre>}
      </div>
    </div>
  );
}

/* =============================================================================================
   Página
   ============================================================================================= */

export function FilePage({ path }: { path: string }) {
  const [info, setInfo] = useState<FileInfo | null>(null);
  const [erro, setErro] = useState<string | null>(null);
  /** Sobe a cada "Recarregar": remonta o leitor, que relê o disco. */
  const [versao, setVersao] = useState(0);
  const pasta = path.replace(/[\\/][^\\/]*$/, "");

  useEffect(() => {
    setErro(null);
    viewerApi.info(path).then(setInfo, (e) => setErro(errMsg(e)));
  }, [path, versao]);

  let leitor: ReactNode = null;
  if (info) {
    const k = info.kind;
    leitor =
      k === "markdown" || k === "html" || k === "text" || k === "csv" ? (
        <LeitorTexto key={versao} path={path} kind={k} />
      ) : k === "image" ? (
        <LeitorImagem key={versao} path={path} name={info.name} />
      ) : k === "docx" ? (
        <LeitorDocx key={versao} path={path} />
      ) : k === "sheet" ? (
        <LeitorPlanilha key={versao} path={path} />
      ) : k === "sqlite" ? (
        <LeitorSqlite key={versao} path={path} />
      ) : (
        <div className="flex flex-col items-start gap-2 text-sm text-muted">
          {k === "pdf" ? "PDF abre no leitor padrão do Windows." : "Este tipo de arquivo não tem visualizador aqui."}
          <Button size="sm" variant="primary" icon={ExternalLink} onClick={() => void viewerApi.open(path).catch((e) => fail("Abrir o arquivo", e))}>
            Abrir no programa padrão
          </Button>
        </div>
      );
  }

  return (
    <div className="layer flex h-full min-h-0 flex-col">
      <header className="flex shrink-0 flex-wrap items-center gap-x-3 gap-y-2 border-b border-line px-5 py-3">
        <div className="min-w-[min(100%,240px)] flex-1">
          <h2 className="ellipsis flex items-center gap-2 text-lg font-semibold text-fg">
            <FileText size={16} className="shrink-0 text-accent-text" />
            <span className="ellipsis">{info?.name ?? path.split(/[\\/]/).pop()}</span>
          </h2>
          <p className="ellipsis mt-0.5 text-xs text-muted" title={path}>
            {info && `${formatBytes(info.size)} · ${ageMs(info.modified_ms)} · `}
            {pasta}
          </p>
        </div>
        <div className="ml-auto flex shrink-0 items-center gap-2">
          <Button variant="secondary" size="sm" icon={RefreshCw} onClick={() => setVersao((v) => v + 1)}>
            Recarregar
          </Button>
          <Button variant="secondary" size="sm" icon={FolderOpen} onClick={() => void viewerApi.open(path, true).catch((e) => fail("Mostrar no Explorer", e))}>
            Mostrar no Explorer
          </Button>
          {info && info.kind !== "binary" && info.kind !== "pdf" && (
            <Button variant="secondary" size="sm" icon={ExternalLink} onClick={() => void viewerApi.open(path).catch((e) => fail("Abrir o arquivo", e))}>
              Abrir fora
            </Button>
          )}
        </div>
      </header>
      <div className="flex min-h-0 flex-1 flex-col p-5">{erro ? <ErrorBox>{erro}</ErrorBox> : info ? leitor : <p className="text-sm text-muted">Carregando…</p>}</div>
    </div>
  );
}
