/**
 * Arquivos `.env` do repositório: a lista no cartão do "Controle de código" e o editor, que
 * abre como ABA na área central (onde ficam as conversas), como o usuário pediu.
 *
 * O backend (`commands/envfiles.rs`) valida o caminho e só toca arquivo com nome de `.env`
 * dentro do repositório. Aqui valem dois cuidados de tela:
 * - o conteúdo é segredo, então nunca vai para toast, título de aba ou `localStorage` (a aba
 *   guarda só `repo` + `path`; o texto é relido do disco ao reabrir);
 * - salvar manda a data de modificação lida junto com o texto, e o backend recusa se o arquivo
 *   mudou no disco nesse meio-tempo (o próprio Claude pode ter editado o `.env`).
 */

import { ChevronRight, FileKey2, RefreshCw, Save, TriangleAlert } from "lucide-react";
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import { toast } from "sonner";
import { cn } from "../lib/cn";
import { errMsg, invoke } from "../lib/tauri";
import { useApp } from "../stores/app";
import { Badge } from "../components/Badge";
import { Button, IconButton } from "../components/Button";
import { ErrorBox } from "../components/Glass";
import { Tooltip } from "../components/Tooltip";

export interface EnvFile {
  /** Relativo à raiz do repositório, com `/`. */
  path: string;
  size: number;
  modified_ms: number;
  /** Versionado no Git: para `.env` com segredo, costuma ser engano. */
  tracked: boolean;
}

export interface EnvContent {
  path: string;
  text: string;
  modified_ms: number;
  tracked: boolean;
}

export const envApi = {
  list: (repo: string) => invoke<EnvFile[]>("env_list", { repo }),
  read: (repo: string, path: string) => invoke<EnvContent>("env_read", { repo, path }),
  write: (repo: string, path: string, text: string, expected_ms: number) => invoke<EnvContent>("env_write", { repo, path, text, expected_ms }),
};

function partes(path: string): { nome: string; pasta: string } {
  const i = path.lastIndexOf("/");
  return i < 0 ? { nome: path, pasta: "" } : { nome: path.slice(i + 1), pasta: path.slice(0, i) };
}

const AVISO_VERSIONADO = "Este arquivo está versionado no Git. Se ele tem segredo de verdade, deveria estar no .gitignore.";

/* =============================================================================================
   Lista no cartão do repositório
   ============================================================================================= */

/**
 * Seção ".env" do cartão. Fechada de saída e carregada só ao abrir: varrer o disco de todos os
 * repositórios na abertura do painel seria custo para algo que se usa de vez em quando.
 */
export function EnvGroup({ repo }: { repo: string }) {
  const [aberto, setAberto] = useState(false);
  const [arquivos, setArquivos] = useState<EnvFile[] | null>(null);
  const [erro, setErro] = useState<string | null>(null);
  const open = useApp((s) => s.open);

  const carregar = useCallback(() => {
    setErro(null);
    envApi
      .list(repo)
      .then(setArquivos)
      .catch((e) => setErro(errMsg(e)));
  }, [repo]);

  useEffect(() => {
    if (aberto) carregar();
  }, [aberto, carregar]);

  return (
    <div className="mt-1.5">
      <div className="group flex h-6 items-center rounded-sm pr-0.5 hover:bg-row-hover">
        <button type="button" aria-expanded={aberto} onClick={() => setAberto((v) => !v)} className="flex min-w-0 flex-1 cursor-pointer items-center gap-1 text-left text-xs font-semibold text-fg-2">
          <ChevronRight size={12} className={cn("shrink-0 text-muted transition-transform", aberto && "rotate-90")} />
          <FileKey2 size={12} className="shrink-0 text-muted" />
          <span className="ellipsis">Arquivos .env</span>
        </button>
        {aberto && (
          <span className="hidden shrink-0 items-center group-focus-within:flex group-hover:flex">
            <IconButton icon={RefreshCw} label="Procurar de novo" size={20} onClick={carregar} />
          </span>
        )}
        {arquivos && <span className="tabular ml-1 shrink-0 rounded-full bg-surface-3 px-1.5 text-2xs text-fg-2">{arquivos.length}</span>}
      </div>
      {aberto && (
        <>
          {erro && <p className="pl-[18px] text-2xs text-danger-text">{erro}</p>}
          {arquivos && arquivos.length === 0 && !erro && <p className="pl-[18px] text-2xs text-muted">Nenhum arquivo .env neste repositório.</p>}
          {arquivos && arquivos.length > 0 && (
            <ul className="list-none">
              {arquivos.map((f) => {
                const { nome, pasta } = partes(f.path);
                return (
                  <li key={f.path} className="flex h-6 items-center rounded-sm pr-0.5 hover:bg-row-hover">
                    <button
                      type="button"
                      onClick={() => open({ kind: "env", repo, path: f.path })}
                      title={`${f.path}\nClique para editar numa aba`}
                      className="flex min-w-0 flex-1 cursor-pointer items-baseline gap-1.5 pl-[18px] text-left focus-visible:outline-offset-[-2px]"
                    >
                      <span className="ellipsis max-w-[70%] shrink-0 text-sm text-fg">{nome}</span>
                      <span className="ellipsis min-w-0 flex-1 text-2xs text-muted">{pasta}</span>
                    </button>
                    {f.tracked && (
                      <Tooltip content={AVISO_VERSIONADO} className="inline-flex shrink-0">
                        <TriangleAlert size={12} className="mx-1 text-warn-text" aria-label="Versionado no Git" />
                      </Tooltip>
                    )}
                  </li>
                );
              })}
            </ul>
          )}
        </>
      )}
    </div>
  );
}

/* =============================================================================================
   Realce de sintaxe
   ============================================================================================= */

/** `recuo`, `export `, NOME, espaço, `=`, resto. */
const ATRIBUICAO = /^(\s*)(export\s+)?([^=\s]+)(\s*)(=)?(.*)$/;
/** Começo de um comentário de fim de linha: `#` precedido de espaço. */
const COMENTARIO_FINAL = /\s#/;

/**
 * Uma linha de `.env` em pedaços coloridos: comentário, `export`, NOME, `=` e valor.
 *
 * Regras do formato (as que valem em dotenv, Docker e shell):
 * - linha que começa com `#` (com ou sem espaço antes) é comentário;
 * - `export NOME=valor` é aceito, o `export` é só prefixo;
 * - o valor vai do primeiro `=` até o fim. Num valor SEM aspas, ` #` começa um comentário de
 *   fim de linha; dentro de aspas, `#` é texto;
 * - linha sem `=` não é atribuição: aparece como aviso, porque quase sempre é erro de digitação.
 */
function LinhaEnv({ linha }: { linha: string }) {
  if (!linha.trim()) return <>{linha}</>;
  if (linha.trimStart().startsWith("#")) return <span className="text-muted italic">{linha}</span>;
  const m = ATRIBUICAO.exec(linha);
  if (!m) return <>{linha}</>;
  const [, recuo, exp, nome, espaco, igual, resto = ""] = m;
  if (!igual) return <span className="text-warn-text underline decoration-dotted">{linha}</span>;
  let valor = resto;
  let comentario = "";
  const v = resto.trimStart();
  if (!v.startsWith('"') && !v.startsWith("'")) {
    const i = resto.search(COMENTARIO_FINAL);
    if (i >= 0) {
      valor = resto.slice(0, i);
      comentario = resto.slice(i);
    }
  }
  return (
    <>
      {recuo}
      {exp && <span className="text-muted">{exp}</span>}
      <span className="font-semibold text-accent-text">{nome}</span>
      {espaco}
      <span className="text-muted">=</span>
      <span className="text-ok-text">{valor}</span>
      {comentario && <span className="text-muted italic">{comentario}</span>}
    </>
  );
}

/**
 * Medidas que a camada colorida e o `<textarea>` PRECISAM ter idênticas, senão o cursor
 * desalinha do texto. Negrito no NOME não entra aqui de propósito: em fonte monoespaçada o
 * negrito tem a mesma largura, então não desloca nada. Ligaduras ficam desligadas nas duas: a
 * Cascadia Code junta `://`, `==`... e a camada colorida corta o texto em pedaços onde a caixa
 * de edição não corta.
 */
const METRICAS = "p-3 font-mono text-sm leading-relaxed whitespace-pre [font-variant-ligatures:none]";

/* =============================================================================================
   Comentar e descomentar linhas
   ============================================================================================= */

/** Comenta: `# ` na frente de cada linha com conteúdo (linha vazia fica como está). */
export function comentar(linhas: string[]): string[] {
  return linhas.map((l) => (l.trim() ? l.replace(/^(\s*)/, "$1# ") : l));
}

/** Descomenta: tira UM `#` do começo (e um espaço depois dele, se houver). */
export function descomentar(linhas: string[]): string[] {
  return linhas.map((l) => l.replace(/^(\s*)# ?/, "$1"));
}

/**
 * Aplica `f` às linhas tocadas pela seleção do `<textarea>` (ou à linha do cursor).
 *
 * A troca é feita com `execCommand("insertText")`, e não mexendo no estado: assim ela entra na
 * pilha de desfazer do próprio campo, e Ctrl+Z desfaz o comentário como desfaz digitação.
 */
function transformarLinhas(ta: HTMLTextAreaElement, f: (linhas: string[]) => string[]): void {
  const v = ta.value;
  const ini = v.lastIndexOf("\n", ta.selectionStart - 1) + 1;
  // Seleção que termina no começo de uma linha não inclui essa linha (como nos editores).
  const fimSel = ta.selectionEnd > ta.selectionStart && v[ta.selectionEnd - 1] === "\n" ? ta.selectionEnd - 1 : ta.selectionEnd;
  const prox = v.indexOf("\n", fimSel);
  const fim = prox < 0 ? v.length : prox;
  const antes = v.slice(ini, fim);
  const depois = f(antes.split("\n")).join("\n");
  if (depois === antes) return;
  ta.focus();
  ta.setSelectionRange(ini, fim);
  // `execCommand` é antigo, mas é o único jeito de editar um campo preservando o desfazer.
  if (!document.execCommand("insertText", false, depois)) ta.setRangeText(depois, ini, fim, "select");
  ta.setSelectionRange(ini, ini + depois.length);
}

/** Quanto tempo o Ctrl+K fica esperando a segunda tecla do acorde. */
const ACORDE_MS = 1500;

/* =============================================================================================
   Editor (aba)
   ============================================================================================= */

export function EnvPage({ repo, path }: { repo: string; path: string }) {
  const [base, setBase] = useState<EnvContent | null>(null);
  const [texto, setTexto] = useState("");
  const [erro, setErro] = useState<string | null>(null);
  const [salvando, setSalvando] = useState(false);
  const area = useRef<HTMLTextAreaElement>(null);
  const fundo = useRef<HTMLDivElement>(null);
  /** Ctrl+K foi apertado e a segunda tecla do acorde ainda não veio (até quando, em ms). */
  const acorde = useRef(0);
  const [emAcorde, setEmAcorde] = useState(false);
  const sujo = base != null && texto !== base.text;
  const { nome, pasta } = partes(path);
  const nomeRepo = repo.split(/[\\/]/).filter(Boolean).pop() ?? repo;

  /**
   * A camada colorida acompanha a rolagem da caixa de edição DESLOCANDO o conteúdo, e não
   * copiando o `scrollTop`. O `<pre>` não tem barras de rolagem: com a barra horizontal do
   * `<textarea>` à vista, a caixa rola uns 12 px a mais do que o `<pre>` conseguiria, e no fim
   * do arquivo o cursor descia meia linha em relação ao texto colorido.
   */
  const sincronizar = () => {
    if (!area.current || !fundo.current) return;
    fundo.current.style.transform = `translate(${-area.current.scrollLeft}px, ${-area.current.scrollTop}px)`;
  };
  // Texto que encolhe (apagar, recarregar) pode mudar a rolagem sem passar pelo `onScroll`.
  useLayoutEffect(sincronizar, [texto]);

  const carregar = useCallback(() => {
    setErro(null);
    envApi
      .read(repo, path)
      .then((c) => {
        setBase(c);
        setTexto(c.text);
      })
      .catch((e) => setErro(errMsg(e)));
  }, [repo, path]);

  useEffect(carregar, [carregar]);

  const salvar = useCallback(async () => {
    if (!base || salvando || texto === base.text) return;
    setSalvando(true);
    setErro(null);
    try {
      const c = await envApi.write(repo, path, texto, base.modified_ms);
      setBase(c);
      setTexto(c.text);
      toast.success(`${path} salvo.`);
    } catch (e) {
      // O erro do backend cita o caminho, nunca o conteúdo.
      setErro(errMsg(e));
    } finally {
      setSalvando(false);
    }
  }, [base, salvando, texto, repo, path]);

  const recarregar = () => {
    if (sujo && !window.confirm("Recarregar do disco descarta o que você editou e ainda não salvou. Continuar?")) return;
    carregar();
  };

  return (
    <div
      className="layer flex h-full min-h-0 flex-col"
      onKeyDown={(e) => {
        if (!(e.ctrlKey || e.metaKey)) return;
        const tecla = e.key.toLowerCase();
        if (tecla === "s") {
          e.preventDefault();
          void salvar();
          return;
        }
        const ta = area.current;
        if (!ta || !base) return;
        // Acorde do Visual Studio: Ctrl+K, e em seguida Ctrl+C (comentar) ou Ctrl+U (descomentar).
        if (tecla === "k") {
          e.preventDefault();
          acorde.current = Date.now() + ACORDE_MS;
          setEmAcorde(true);
          window.setTimeout(() => {
            if (Date.now() >= acorde.current) setEmAcorde(false);
          }, ACORDE_MS + 50);
          return;
        }
        if (Date.now() < acorde.current && (tecla === "c" || tecla === "u")) {
          // Dentro do acorde, Ctrl+C NÃO copia: comenta. Fora dele, segue copiando normalmente.
          e.preventDefault();
          acorde.current = 0;
          setEmAcorde(false);
          transformarLinhas(ta, tecla === "c" ? comentar : descomentar);
          return;
        }
      }}
    >
      <header className="flex shrink-0 flex-wrap items-center gap-x-3 gap-y-2 border-b border-line px-5 py-3">
        <div className="min-w-[min(100%,240px)] flex-1">
          <h2 className="flex items-center gap-2 text-lg font-semibold text-fg">
            <FileKey2 size={16} className="shrink-0 text-accent-text" />
            <span className="ellipsis">{nome}</span>
            {sujo && <span className="shrink-0 text-xs font-normal text-warn-text">não salvo</span>}
          </h2>
          <p className="ellipsis mt-0.5 text-xs text-muted" title={`${repo}\\${path.replace(/\//g, "\\")}`}>
            {nomeRepo}
            {pasta && ` · ${pasta}`}
          </p>
        </div>
        <div className="ml-auto flex shrink-0 items-center gap-2">
          {base?.tracked && (
            <Tooltip content={AVISO_VERSIONADO} className="inline-flex shrink-0">
              <Badge tone="warn" icon={TriangleAlert}>
                versionado no Git
              </Badge>
            </Tooltip>
          )}
          <Button variant="secondary" size="sm" icon={RefreshCw} onClick={recarregar}>
            Recarregar
          </Button>
          <Button variant="primary" size="sm" icon={Save} loading={salvando} disabled={!sujo} onClick={() => void salvar()} title="Salvar (Ctrl+S)">
            Salvar
          </Button>
        </div>
      </header>

      {erro && (
        <div className="shrink-0 px-5 pt-3">
          <ErrorBox>{erro}</ErrorBox>
        </div>
      )}

      <div className="min-h-0 flex-1 p-5">
        {/* Duas camadas com as MESMAS medidas: por baixo o texto colorido, por cima a caixa de
            edição com o texto transparente (o cursor e a seleção continuam visíveis). */}
        <div className="relative h-full w-full overflow-hidden rounded-md border border-line bg-surface-2 focus-within:border-accent-text">
          <pre aria-hidden className={cn("pointer-events-none absolute inset-0 m-0 overflow-hidden text-fg", METRICAS)}>
            <div ref={fundo} className="w-max">
              {texto.split("\n").map((l, i) => (
                <div key={i} className="min-h-[1lh]">
                  <LinhaEnv linha={l} />
                </div>
              ))}
            </div>
          </pre>
          <textarea
            ref={area}
            value={texto}
            onChange={(e) => setTexto(e.target.value)}
            onScroll={sincronizar}
            disabled={!base}
            spellCheck={false}
            autoCapitalize="off"
            autoCorrect="off"
            wrap="off"
            aria-label={`Conteúdo de ${path}`}
            placeholder={base ? "Arquivo vazio. Uma variável por linha: NOME=valor" : erro ? "" : "Carregando…"}
            // Sem quebra de linha: num `.env`, um valor longo quebrado parece duas variáveis.
            className={cn(
              "absolute inset-0 h-full w-full resize-none overflow-auto border-0 bg-transparent text-transparent caret-[var(--text-1)] outline-none select-text placeholder:text-muted",
              METRICAS,
            )}
          />
        </div>
      </div>

      <footer className="flex shrink-0 items-center gap-2 border-t border-line px-5 py-2 text-2xs text-muted">
        {emAcorde ? (
          <span className="text-accent-text">Ctrl+K apertado: agora Ctrl+C comenta, Ctrl+U descomenta</span>
        ) : (
          <span title="Ctrl+K e depois Ctrl+C comenta as linhas selecionadas (ou a linha do cursor); Ctrl+K e depois Ctrl+U descomenta.">
            Ctrl+S salva · Ctrl+K Ctrl+C comenta · Ctrl+K Ctrl+U descomenta
          </span>
        )}
        <span>·</span>
        <span className="font-semibold text-accent-text">NOME</span>
        <span>=</span>
        <span className="text-ok-text">valor</span>
        <span className="italic"># comentário</span>
        {base && (
          <>
            <span className="flex-1" />
            <span>{texto.split("\n").filter((l) => l.trim() && !l.trim().startsWith("#")).length} variável(is)</span>
          </>
        )}
      </footer>
    </div>
  );
}
