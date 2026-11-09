/**
 * Decisões pendentes, em linha no fim da conversa. Porte de `ui-leptos/src/chat/permission.rs`.
 *
 * Três cartões:
 * - **ferramenta**: Permitir / Permitir sempre (mostrando a regra que será gravada) / Negar com
 *   motivo;
 * - **plano** (ExitPlanMode): plano renderizado, "Aprovar e aceitar edições", "Aprovar
 *   (manual)" ou "Continuar planejando" com comentário;
 * - **perguntas** (AskUserQuestion): cartões de opção, `multiSelect`, campo "Outro" e preview em
 *   monospace.
 *
 * Atalhos (só quando a aba está visível, o foco não está numa caixa de texto e o visualizador de
 * imagem está fechado): `1`, `2`, `3` na ordem dos botões, `Enter` confirma, `Esc` nega/recusa.
 * Valem apenas para o PRIMEIRO pedido pendente, senão duas permissões na tela responderiam
 * juntas na mesma tecla.
 *
 * POR QUE EM LINHA E NÃO NO `<Modal>`: a decisão depende do que está na conversa (o diff que a
 * ferramenta quer aplicar, o plano, o comando). Um modal tampa justamente o contexto que o
 * usuário precisa ler para decidir, e some com a rolagem da transcrição. Do `Modal` ficam as
 * receitas de movimento (`panelVariants` + `pop`) e o `AnimatePresence`, que é o que o briefing
 * pedia de verdade.
 */

import { AnimatePresence, motion } from "motion/react";
import { Ban, Check, CircleHelp, ClipboardList, Ellipsis, Lightbulb, ShieldCheck } from "lucide-react";
import { useEffect, useMemo, useRef, useState, type CSSProperties, type ReactNode } from "react";
import { toast } from "sonner";
import { cn } from "../lib/cn";
import { panelVariants, pop } from "../lib/motion";
import { useApp } from "../stores/app";
import { Badge } from "../components/Badge";
import { Button } from "../components/Button";
import { TextArea, TextInput } from "../components/controls";
import { Tooltip } from "../components/Tooltip";
import { useChat, useChatStore } from "./context";
import { toolIcon } from "./icons";
import { isImageViewerOpen } from "./ImageViewer";
import type { PermissionView } from "./types";

/* =============================================================================================
   Atalhos de teclado
   ============================================================================================= */

/** O foco está num campo de texto? (Aí os atalhos de número não valem.) */
function digitando(e: KeyboardEvent): boolean {
  const el = e.target as Element | null;
  return !!el && ["TEXTAREA", "INPUT", "SELECT"].includes(el.tagName);
}

/**
 * Registra os atalhos do cartão `requestId`. `handler` devolve `true` quando tratou a tecla (aí
 * paramos a propagação, para o `Esc` não interromper o turno junto).
 */
function useShortcuts(requestId: string, handler: (e: KeyboardEvent) => boolean) {
  const store = useChatStore();
  // Ref para o efeito não reinstalar o ouvinte a cada render (o handler fecha sobre estado).
  const atual = useRef(handler);
  atual.current = handler;

  useEffect(() => {
    const h = (e: KeyboardEvent) => {
      if (e.defaultPrevented || e.ctrlKey || e.altKey || e.metaKey) return;
      // O visualizador de imagem em tela cheia tem o foco: `1` não pode aprovar nada.
      if (isImageViewerOpen()) return;
      const s = store.getState();
      if (useApp.getState().active !== s.tab) return;
      if (s.perms[0]?.request_id !== requestId) return;
      if (atual.current(e)) {
        e.preventDefault();
        e.stopPropagation();
      }
    };
    window.addEventListener("keydown", h);
    return () => window.removeEventListener("keydown", h);
  }, [requestId, store]);
}

/* =============================================================================================
   Pedaços comuns
   ============================================================================================= */

/** Tecla de atalho desenhada. A cor sai de `currentColor`, então combina com o botão de dentro. */
function Kbd({ children }: { children: ReactNode }) {
  return (
    <span
      className="inline-flex h-4 min-w-4 items-center justify-center rounded-xs px-1 font-mono text-2xs leading-none"
      style={{ background: "color-mix(in srgb, currentColor 18%, transparent)" } as CSSProperties}
    >
      {children}
    </span>
  );
}

/**
 * Casca do cartão de decisão.
 *
 * **Sem `glass-*`**: o cartão mora dentro da transcrição, que rola, e `backdrop-filter` em item
 * de lista rolável trava a rolagem. A ênfase vem da borda no acento da conta + elevação.
 */
function Card({ children, tone, className }: { children: ReactNode; tone?: "warn"; className?: string }) {
  return (
    <motion.div
      variants={panelVariants}
      initial="initial"
      animate="animate"
      exit="exit"
      transition={pop}
      className={cn(
        "flex min-w-0 flex-col gap-2.5 rounded-lg border bg-surface-3 px-3.5 py-3 shadow-e3",
        tone === "warn" ? "border-warn-text/55" : "border-acc-line",
        className,
      )}
    >
      {children}
    </motion.div>
  );
}

function Head({ icon: Icone, title, summary, extra }: { icon: typeof Check; title: string; summary?: string; extra?: ReactNode }) {
  return (
    <div className="flex min-w-0 items-center gap-2">
      <span className="flex h-6 w-6 shrink-0 items-center justify-center rounded-sm bg-acc-soft text-acc-text">
        <Icone size={14} />
      </span>
      <strong className="shrink-0 text-base text-fg">{title}</strong>
      {summary && (
        <span className="ellipsis min-w-0 flex-1 font-mono text-xs text-muted" title={summary}>
          {summary}
        </span>
      )}
      {extra}
    </div>
  );
}

/* =============================================================================================
   Painel: todos os pedidos pendentes da aba
   ============================================================================================= */

export function PermissionPanel() {
  const perms = useChat((s) => s.perms);
  return (
    <AnimatePresence initial={false}>
      {perms.map((p) => (
        <motion.div key={p.request_id} layout className="min-w-0">
          {p.kind === "plan" ? <PlanCard p={p} /> : p.kind === "question" ? <QuestionCard p={p} /> : <ToolPermission p={p} />}
        </motion.div>
      ))}
    </AnimatePresence>
  );
}

/* =============================================================================================
   Permissão de ferramenta
   ============================================================================================= */

function ToolPermission({ p }: { p: PermissionView }) {
  const responder = useChat((s) => s.respondPermission);
  const [negando, setNegando] = useState(false);
  const [motivo, setMotivo] = useState("");

  const temSempre = p.can_always && p.suggestions.length > 0;
  const act = (d: Record<string, unknown>) => responder(p.request_id, d);
  // `autoFocus` no campo: ele monta junto com a caixa, então não precisa de ref (e os campos de
  // `components/controls.tsx` não são `forwardRef`).
  const abrirNegar = () => setNegando(true);
  const negar = () => act({ type: "deny", message: motivo });

  useShortcuts(p.request_id, (e) => {
    if (digitando(e)) {
      // Na caixa de motivo: Enter nega com o motivo, Esc fecha a caixa.
      if (negando && e.key === "Enter" && !e.shiftKey) {
        negar();
        return true;
      }
      if (negando && e.key === "Escape") {
        setNegando(false);
        return true;
      }
      return false;
    }
    switch (e.key) {
      case "1":
      case "Enter":
        act({ type: "allow" });
        return true;
      case "2":
        if (!temSempre) return false;
        act({ type: "allow_always" });
        return true;
      case "3":
        abrirNegar();
        return true;
      case "Escape":
        act({ type: "deny" });
        return true;
      default:
        return false;
    }
  });

  const rotuloSempre = p.suggestions.length === 1 ? p.suggestions[0]! : "Permitir sempre";

  return (
    <Card tone={p.default_to_no ? "warn" : undefined}>
      <Head
        icon={toolIcon(p.tool_name)}
        title={p.title ?? `Permitir ${p.display_name}?`}
        summary={p.summary}
        extra={
          p.agent_id ? (
            <Tooltip content={p.agent_id}>
              <Badge tone="neutral">sub-agente</Badge>
            </Tooltip>
          ) : undefined
        }
      />
      {p.description && p.description !== p.summary && <div className="text-sm text-fg-2">{p.description}</div>}
      {p.decision_reason && <div className="text-sm text-muted">{p.decision_reason}</div>}
      {p.blocked_path && (
        <div className="text-sm text-muted">
          Caminho: <code className="rounded-xs bg-surface-2 px-1">{p.blocked_path}</code>
        </div>
      )}
      {/* Entrada renderizada pelo backend: comando realçado, diff da edição. Já sanitizada. */}
      {p.input_html && <div className="tool-html min-w-0" dangerouslySetInnerHTML={{ __html: p.input_html }} />}

      <div className="flex flex-wrap items-center gap-2">
        <Button variant="primary" size="sm" icon={Check} onClick={() => act({ type: "allow" })}>
          <Kbd>1</Kbd>
          Permitir
        </Button>
        {temSempre && (
          <Tooltip content={p.suggestions.join("\n")}>
            <Button variant="subtle" size="sm" icon={ShieldCheck} onClick={() => act({ type: "allow_always" })}>
              <Kbd>2</Kbd>
              <span className="ellipsis max-w-[22rem]">{rotuloSempre}</span>
            </Button>
          </Tooltip>
        )}
        <Button variant="danger-outline" size="sm" icon={Ban} onClick={() => (negando ? setNegando(false) : abrirNegar())}>
          <Kbd>3</Kbd>
          Negar…
        </Button>
      </div>

      {temSempre && p.suggestions.length > 1 && (
        <ul className="list-disc pl-5 text-xs text-muted">
          {p.suggestions.map((s) => (
            <li key={s}>{s}</li>
          ))}
        </ul>
      )}

      <AnimatePresence initial={false}>
        {negando && (
          <motion.div
            initial={{ opacity: 0, height: 0 }}
            animate={{ opacity: 1, height: "auto" }}
            exit={{ opacity: 0, height: 0 }}
            transition={pop}
            className="overflow-hidden"
          >
            <div className="flex flex-col gap-2 pt-1">
              <TextArea
                autoFocus
                rows={2}
                placeholder="O que o Claude deve fazer diferente? (opcional; Enter envia)"
                value={motivo}
                onChange={(e) => setMotivo(e.target.value)}
                className="font-sans"
              />
              <div className="flex flex-wrap gap-2">
                <Button variant="danger" size="sm" onClick={negar}>
                  Negar e explicar
                </Button>
                <Button variant="ghost" size="sm" onClick={() => act({ type: "deny" })}>
                  Negar e parar (Esc)
                </Button>
              </div>
            </div>
          </motion.div>
        )}
      </AnimatePresence>
    </Card>
  );
}

/* =============================================================================================
   Aprovação de plano (ExitPlanMode)
   ============================================================================================= */

function PlanCard({ p }: { p: PermissionView }) {
  const responder = useChat((s) => s.respondPermission);
  const [comentando, setComentando] = useState(false);
  const [comentario, setComentario] = useState("");

  const act = (d: Record<string, unknown>) => responder(p.request_id, d);
  const abrirComentario = () => setComentando(true);
  const continuar = () => act({ type: "keep_planning", comment: comentario });

  useShortcuts(p.request_id, (e) => {
    if (digitando(e)) {
      if (comentando && e.key === "Enter" && !e.shiftKey) {
        continuar();
        return true;
      }
      return false;
    }
    switch (e.key) {
      case "1":
        act({ type: "approve_plan", mode: "acceptEdits" });
        return true;
      case "2":
        act({ type: "approve_plan", mode: "default" });
        return true;
      case "3":
        abrirComentario();
        return true;
      case "Escape":
        act({ type: "keep_planning" });
        return true;
      default:
        return false;
    }
  });

  const html = p.plan_html ?? p.input_html;

  return (
    <Card>
      <Head icon={ClipboardList} title="Plano pronto para revisão" summary={p.plan_file ?? undefined} />
      {/* O plano pode ser longo: rola dentro da própria caixa, em vez de empurrar a conversa. */}
      <div className="prose max-h-[420px] min-w-0 overflow-auto rounded-md border border-line bg-surface-2 px-3 py-2" dangerouslySetInnerHTML={{ __html: html }} />
      <div className="flex flex-wrap items-center gap-2">
        <Button variant="primary" size="sm" icon={Check} onClick={() => act({ type: "approve_plan", mode: "acceptEdits" })}>
          <Kbd>1</Kbd>
          Aprovar e aceitar edições
        </Button>
        <Button variant="subtle" size="sm" onClick={() => act({ type: "approve_plan", mode: "default" })}>
          <Kbd>2</Kbd>
          Aprovar (aprovar cada edição)
        </Button>
        <Button variant="subtle" size="sm" icon={Lightbulb} onClick={() => (comentando ? setComentando(false) : abrirComentario())}>
          <Kbd>3</Kbd>
          Continuar planejando…
        </Button>
      </div>
      <AnimatePresence initial={false}>
        {comentando && (
          <motion.div
            initial={{ opacity: 0, height: 0 }}
            animate={{ opacity: 1, height: "auto" }}
            exit={{ opacity: 0, height: 0 }}
            transition={pop}
            className="overflow-hidden"
          >
            <div className="flex flex-col gap-2 pt-1">
              <TextArea
                autoFocus
                rows={2}
                placeholder="Comentário para o Claude ajustar o plano (opcional; Enter envia)"
                value={comentario}
                onChange={(e) => setComentario(e.target.value)}
                className="font-sans"
              />
              <Button variant="secondary" size="sm" className="self-start" onClick={continuar}>
                Enviar e continuar planejando
              </Button>
            </div>
          </motion.div>
        )}
      </AnimatePresence>
    </Card>
  );
}

/* =============================================================================================
   Perguntas (AskUserQuestion)
   ============================================================================================= */

interface Opcao {
  label: string;
  description: string;
  preview: string | null;
}

interface Pergunta {
  question: string;
  header: string;
  multi: boolean;
  options: Opcao[];
}

/** Resposta em construção de uma pergunta. */
interface Resposta {
  /** Rótulos escolhidos (um só, quando não é `multiSelect`). */
  sel: string[];
  outroLigado: boolean;
  outro: string;
  /** Opção cujo preview está à mostra (hover ou seleção). */
  preview: string | null;
}

const texto = (v: unknown, k: string): string => {
  const o = v as Record<string, unknown> | null;
  const x = o?.[k];
  return typeof x === "string" ? x : "";
};

function parseQuestions(input: unknown): Pergunta[] {
  const qs = (input as { questions?: unknown } | null)?.questions;
  if (!Array.isArray(qs)) return [];
  return qs.map((q) => ({
    question: texto(q, "question"),
    header: texto(q, "header"),
    multi: (q as { multiSelect?: unknown }).multiSelect === true,
    options: (() => {
      const os = (q as { options?: unknown }).options;
      if (!Array.isArray(os)) return [];
      return os.map((o) => ({
        label: texto(o, "label"),
        description: texto(o, "description"),
        preview: texto(o, "preview") || null,
      }));
    })(),
  }));
}

/** Resposta no formato do CLI: rótulos juntos com ", " e o texto de "Outro" no fim. */
function montarResposta(r: Resposta): string {
  const partes = [...r.sel];
  if (r.outroLigado && r.outro.trim()) partes.push(r.outro.trim());
  return partes.join(", ");
}

function QuestionCard({ p }: { p: PermissionView }) {
  const responder = useChat((s) => s.respondPermission);
  const perguntas = useMemo(() => parseQuestions(p.input), [p.input]);
  const [respostas, setRespostas] = useState<Resposta[]>(() => perguntas.map(() => ({ sel: [], outroLigado: false, outro: "", preview: null })));

  const mexer = (i: number, f: (r: Resposta) => Resposta) => setRespostas((v) => v.map((r, j) => (j === i ? f(r) : r)));

  const escolher = (i: number, label: string) => {
    const q = perguntas[i]!;
    mexer(i, (r) => {
      if (q.multi) {
        const tem = r.sel.includes(label);
        return { ...r, sel: tem ? r.sel.filter((x) => x !== label) : [...r.sel, label], preview: label };
      }
      return { ...r, sel: [label], outroLigado: false, preview: label };
    });
  };

  const pronto = respostas.every((r) => montarResposta(r) !== "");

  const enviar = () => {
    if (!pronto) {
      toast.error("Responda todas as perguntas antes de enviar.");
      return;
    }
    const answers: [string, string][] = perguntas.map((q, i) => [q.question, montarResposta(respostas[i]!)]);
    responder(p.request_id, { type: "answers", answers });
  };
  const recusar = () => responder(p.request_id, { type: "deny" });

  useShortcuts(p.request_id, (e) => {
    if (digitando(e)) return false;
    if (e.key === "Enter") {
      enviar();
      return true;
    }
    if (e.key === "Escape") {
      recusar();
      return true;
    }
    // Números escolhem opções da primeira pergunta ainda sem resposta (ou da última).
    const n = Number(e.key);
    if (!Number.isInteger(n) || n < 1) return false;
    const i = respostas.findIndex((r) => montarResposta(r) === "");
    const alvo = i >= 0 ? i : perguntas.length - 1;
    const opcao = perguntas[alvo]?.options[n - 1];
    if (!opcao) return false;
    escolher(alvo, opcao.label);
    return true;
  });

  return (
    <Card>
      <Head icon={CircleHelp} title={perguntas.length > 1 ? "O Claude tem algumas perguntas" : "O Claude tem uma pergunta"} />
      {perguntas.map((q, i) => {
        const r = respostas[i]!;
        // Preview da opção em foco (ou da última escolhida). Com "Outro" ligado numa pergunta de
        // escolha única, não há preview: a resposta é texto livre.
        const rotuloPreview = r.outroLigado && !q.multi ? null : (r.preview ?? r.sel[r.sel.length - 1] ?? null);
        const preview = rotuloPreview ? (q.options.find((o) => o.label === rotuloPreview)?.preview ?? null) : null;
        return (
          <div key={`${i}-${q.question}`} className="flex min-w-0 flex-col gap-2">
            <div className="flex flex-wrap items-center gap-2 text-base font-semibold text-fg">
              {q.header && <Badge tone="acc">{q.header}</Badge>}
              <span>{q.question}</span>
              {q.multi && <span className="text-xs font-normal text-muted">(escolha uma ou mais)</span>}
            </div>
            <div className="grid gap-2" style={{ gridTemplateColumns: "repeat(auto-fill, minmax(220px, 1fr))" }}>
              {q.options.map((o, k) => {
                const ligada = r.sel.includes(o.label);
                return (
                  <motion.button
                    key={o.label}
                    type="button"
                    whileTap={{ scale: 0.98 }}
                    transition={pop}
                    onClick={() => escolher(i, o.label)}
                    onPointerEnter={() => mexer(i, (x) => ({ ...x, preview: o.label }))}
                    className={cn(
                      "flex min-w-0 cursor-pointer items-start gap-2 rounded-md border px-2.5 py-2 text-left transition-colors",
                      ligada ? "border-acc bg-acc-soft" : "border-line bg-surface-2 hover:border-line-strong hover:bg-row-hover",
                    )}
                  >
                    <span
                      className={cn(
                        "flex h-[18px] w-[18px] shrink-0 items-center justify-center rounded-xs font-mono text-2xs",
                        ligada ? "bg-acc text-white" : "bg-surface-4 text-muted",
                      )}
                    >
                      {ligada ? <Check size={11} strokeWidth={3} /> : k + 1}
                    </span>
                    <span className="flex min-w-0 flex-col gap-0.5">
                      <span className="text-sm font-semibold text-fg">{o.label}</span>
                      {o.description && <span className="text-xs text-muted">{o.description}</span>}
                    </span>
                  </motion.button>
                );
              })}
              <motion.button
                type="button"
                whileTap={{ scale: 0.98 }}
                transition={pop}
                onClick={() =>
                  mexer(i, (x) => {
                    const on = !x.outroLigado;
                    return { ...x, outroLigado: on, preview: null, sel: on && !q.multi ? [] : x.sel };
                  })
                }
                className={cn(
                  "flex min-w-0 cursor-pointer items-start gap-2 rounded-md border px-2.5 py-2 text-left transition-colors",
                  r.outroLigado ? "border-acc bg-acc-soft" : "border-line bg-surface-2 hover:border-line-strong hover:bg-row-hover",
                )}
              >
                {/* Ícone do lucide, e não o glifo "…": as outras opções mostram um NÚMERO (que
                    é o atalho de teclado), e "Outro" não tem atalho — então aqui vai um ícone. */}
                <span className={cn("flex h-[18px] w-[18px] shrink-0 items-center justify-center rounded-xs", r.outroLigado ? "bg-acc text-white" : "bg-surface-4 text-muted")}>
                  <Ellipsis size={11} strokeWidth={2.5} />
                </span>
                <span className="text-sm font-semibold text-fg">Outro</span>
              </motion.button>
            </div>
            <AnimatePresence initial={false}>
              {r.outroLigado && (
                <motion.div initial={{ opacity: 0, height: 0 }} animate={{ opacity: 1, height: "auto" }} exit={{ opacity: 0, height: 0 }} transition={pop} className="overflow-hidden">
                  <TextInput
                    autoFocus
                    placeholder="Sua resposta"
                    value={r.outro}
                    onChange={(e) => mexer(i, (x) => ({ ...x, outro: e.target.value }))}
                    className="max-w-[520px]"
                  />
                </motion.div>
              )}
            </AnimatePresence>
            <AnimatePresence initial={false} mode="wait">
              {preview && (
                <motion.pre
                  key={rotuloPreview}
                  initial={{ opacity: 0, y: -4 }}
                  animate={{ opacity: 1, y: 0 }}
                  exit={{ opacity: 0 }}
                  transition={{ duration: 0.12 }}
                  className="m-0 max-h-[260px] overflow-auto rounded-md border border-line bg-surface-2 px-3 py-2.5 font-mono text-xs whitespace-pre text-fg-2"
                >
                  {preview}
                </motion.pre>
              )}
            </AnimatePresence>
          </div>
        );
      })}
      <div className="flex flex-wrap items-center gap-2">
        <Button variant="primary" size="sm" icon={Check} disabled={!pronto} onClick={enviar}>
          <Kbd>Enter</Kbd>
          Responder
        </Button>
        <Button variant="ghost" size="sm" icon={Ban} onClick={recusar}>
          <Kbd>Esc</Kbd>
          Recusar
        </Button>
      </div>
    </Card>
  );
}
