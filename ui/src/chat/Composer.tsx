/**
 * Composer do chat: caixa que cresce, menus de `/comandos` e `@arquivos`, imagens (colar,
 * arrastar ou anexar) com miniatura clicável, seletores de modo/modelo/esforço, indicador de
 * atividade, botão parar e fila de mensagens. Porte de `ui-leptos/src/chat/composer.rs`.
 *
 * Teclas: `Enter` envia, `Shift+Enter` quebra linha, `Esc` interrompe o turno (ou fecha o menu),
 * `Shift+Tab` alterna o modo de permissão, setas + `Enter`/`Tab` escolhem no menu.
 *
 * SIMPLIFICAÇÃO EM RELAÇÃO AO LEPTOS: o original convertia índice UTF-16 (que é o que
 * `selectionStart` dá) para índice de byte (que é o que o `&str` do Rust usa), com
 * `utf16_to_byte`/`byte_to_utf16`. Em JavaScript a string JÁ é UTF-16, então o índice do cursor
 * e o índice da string são a mesma coisa e as duas funções desapareceram. Um emoji no meio da
 * mensagem continua funcionando.
 */

import { AnimatePresence, motion } from "motion/react";
import { ArrowDown, ClipboardList, ImagePlus, ListPlus, Loader2, Send, Shield, ShieldAlert, ShieldCheck, Square, X } from "lucide-react";
import { useCallback, useEffect, useId, useMemo, useRef, useState, type CSSProperties } from "react";
import { toast } from "sonner";
import { cn } from "../lib/cn";
import { panelVariants, pop, snappy, stagger } from "../lib/motion";
import { Badge } from "../components/Badge";
import { Button, IconButton } from "../components/Button";
import { Segmented, type SegmentOption } from "../components/controls";
import { Tooltip } from "../components/Tooltip";
import { chatApi } from "./api";
import { useChat, useChatStore } from "./context";
import { Thumb, type ChatImage } from "./ImageViewer";
import { modeCycle, modeLabel, type ImageAtt } from "./types";

/** Tamanho máximo de imagem aceito pela API (o base64 já conta). */
const MAX_IMAGE_BYTES = 5 * 1024 * 1024;
/** Altura máxima da caixa de texto antes de rolar. */
const MAX_ALTURA = 280;
const ALTURA_MIN = 44;
const ESFORCOS_PADRAO = ["low", "medium", "high", "xhigh", "max"];
const TIPOS_ACEITOS = ["image/png", "image/jpeg", "image/gif", "image/webp"];

/* =============================================================================================
   Menu de `/` e `@`
   ============================================================================================= */

interface MenuItem {
  label: string;
  detail: string;
  hint: string;
  /** Texto que substitui o trecho entre `start` e `end`. */
  insert: string;
  badge: string;
}

interface Menu {
  slash: boolean;
  start: number;
  end: number;
  items: MenuItem[];
  sel: number;
}

/* =============================================================================================
   Seletor compacto
   ============================================================================================= */

/**
 * Select da altura da barra (h-8).
 *
 * O `Select` de `components/controls.tsx` é h-9 e `text-base` — certo para formulário, alto
 * demais para a barra do composer, e sobrescrever o tamanho por `className` não é confiável
 * (duas utilidades do Tailwind no mesmo eixo: quem ganha é a ordem no CSS, não no atributo).
 * Então aqui vai um irmão pequeno que usa EXATAMENTE os mesmos tokens do original: fundo
 * `surface-2`, borda `line`, foco em `accent-text` e a seta desenhada à mão (a nativa do WebView2
 * ignora o tema e sai cinza-claro no escuro). Se um dia o design system ganhar `size` no
 * `Select`, isto aqui vira uma linha.
 */
function BarSelect<T extends string>({
  value,
  onChange,
  options,
  ariaLabel,
  className,
  onOpen,
}: {
  value: T;
  onChange: (v: T) => void;
  options: { value: T; label: string; title?: string }[];
  ariaLabel: string;
  className?: string;
  onOpen?: () => void;
}) {
  return (
    <select
      aria-label={ariaLabel}
      title={ariaLabel}
      value={value}
      onChange={(e) => onChange(e.target.value as T)}
      onFocus={onOpen}
      onMouseDown={onOpen}
      className={cn(
        "h-8 min-w-0 max-w-[190px] cursor-pointer appearance-none text-ellipsis rounded-md border border-line bg-surface-2 pr-6 pl-2.5 text-sm text-fg-2 outline-none transition-colors hover:text-fg focus:border-accent-text",
        className,
      )}
      style={{
        backgroundImage: "linear-gradient(45deg, transparent 50%, currentColor 50%), linear-gradient(135deg, currentColor 50%, transparent 50%)",
        backgroundPosition: "right 12px center, right 7px center",
        backgroundSize: "5px 5px, 5px 5px",
        backgroundRepeat: "no-repeat",
      }}
    >
      {options.map((o) => (
        <option key={o.value} value={o.value} title={o.title}>
          {o.label}
        </option>
      ))}
    </select>
  );
}

/* =============================================================================================
   Composer
   ============================================================================================= */

export function Composer({ irAoFim }: { irAoFim?: () => void } = {}) {
  const store = useChatStore();
  const acoes = store.getState();

  const busy = useChat((s) => s.busy);
  const starting = useChat((s) => s.starting);
  const status = useChat((s) => s.status);
  const mode = useChat((s) => s.mode);
  const model = useChat((s) => s.model);
  const effort = useChat((s) => s.effort);
  const models = useChat((s) => s.models);
  const comandos = useChat((s) => s.commands);
  const bypassAllowed = useChat((s) => s.bypassAllowed);
  const fila = useChat((s) => s.queue);
  const perms = useChat((s) => s.perms);
  const live = useChat((s) => s.live);
  const thinkingTokens = useChat((s) => s.thinkingTokens);
  // Ferramenta rodando agora = último card sem resultado (é o que o indicador mostra).
  const subagentesVivos = useChat((s) => Object.keys(s.subagentLive).length);
  const ferramenta = useChat((s) => {
    const ultimo = s.entries[s.entries.length - 1];
    return ultimo?.item.kind === "tool" && !ultimo.item.result ? ultimo.item.name : null;
  });

  const [texto, setTexto] = useState("");
  const [imagens, setImagens] = useState<ImageAtt[]>([]);
  const [menu, setMenu] = useState<Menu | null>(null);
  const [arrastando, setArrastando] = useState(false);
  const ta = useRef<HTMLTextAreaElement>(null);
  /** Id do menu de `/` e `@`, para o `aria-controls`/`aria-activedescendant` da caixa. */
  const idMenu = useId();
  // Andar com as setas leva o item destacado para dentro da área visível do menu.
  const selMenu = menu?.sel;
  useEffect(() => {
    if (selMenu != null) document.getElementById(`${idMenu}-${selMenu}`)?.scrollIntoView({ block: "nearest" });
  }, [selMenu, idMenu]);
  const arquivo = useRef<HTMLInputElement>(null);
  /** Contador para descartar respostas atrasadas do `list_files`. */
  const pedidoArquivos = useRef(0);
  /** Timer do atraso de 110 ms antes de buscar arquivos (não busca a cada tecla). */
  const timerArquivos = useRef<number | undefined>(undefined);

  /* ---- caixa que cresce ------------------------------------------------------------------- */
  const autosize = useCallback(() => {
    const el = ta.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = `${Math.max(ALTURA_MIN, Math.min(el.scrollHeight, MAX_ALTURA))}px`;
  }, []);

  useEffect(autosize, [texto, autosize]);

  /* ---- imagens ---------------------------------------------------------------------------- */
  const lerImagem = useCallback((file: File) => {
    if (!file.type.startsWith("image/")) return;
    if (!TIPOS_ACEITOS.includes(file.type)) {
      toast.error(`Formato de imagem não suportado: ${file.type}`);
      return;
    }
    // O base64 cresce ~33%: o limite de arquivo é 3/4 do limite da API.
    if (file.size > (MAX_IMAGE_BYTES * 3) / 4) {
      toast.error("Imagem grande demais (máx. ~3,7 MB).");
      return;
    }
    const leitor = new FileReader();
    leitor.onload = () => {
      const url = typeof leitor.result === "string" ? leitor.result : "";
      const data = url.split(",")[1];
      if (!data) return;
      setImagens((v) => [...v, { media_type: file.type, data, url, name: file.name || "imagem" }]);
    };
    leitor.readAsDataURL(file);
  }, []);

  /** As anexadas, no formato do visualizador (para a miniatura abrir em tela cheia). */
  const paraVisualizador: ChatImage[] = useMemo(
    () => imagens.map((im, i) => ({ id: `comp-${i}-${im.name}-${im.data.length}`, mediaType: im.media_type, data: im.data, name: im.name })),
    [imagens],
  );

  /* ---- menus de `/` e `@` ----------------------------------------------------------------- */
  const atualizarMenu = useCallback(() => {
    const el = ta.current;
    if (!el) return;
    const valor = el.value;
    const cursor = el.selectionStart ?? 0;
    const antes = valor.slice(0, cursor);

    // `/comando`: só no começo da mensagem e enquanto não houver espaço.
    if (valor.startsWith("/") && !/\s/.test(antes)) {
      const q = antes.slice(1).toLowerCase();
      if (comandos.length === 0) acoes.loadCaps();
      const pontuados = comandos
        .map((c) => {
          const n = c.name.toLowerCase();
          const score = n.startsWith(q) ? 3 : n.includes(q) ? 2 : q && c.description.toLowerCase().includes(q) ? 1 : 0;
          return { score, c };
        })
        .filter((x) => x.score > 0)
        // Melhor pontuação primeiro; empate vai para o nome mais curto (o mais específico).
        .sort((a, b) => b.score - a.score || a.c.name.length - b.c.name.length)
        .slice(0, 14);
      const items: MenuItem[] = pontuados.map(({ c }) => ({
        label: `/${c.name}`,
        detail: c.description,
        hint: c.argument_hint,
        insert: `/${c.name} `,
        badge: c.kind === "skill" ? "skill" : "",
      }));
      // Lista vazia com comandos já carregados = nada casou: fecha em vez de mostrar vazio.
      setMenu(items.length === 0 && comandos.length > 0 ? null : { slash: true, start: 0, end: cursor, items, sel: 0 });
      return;
    }

    // `@arquivo`: em qualquer lugar, depois de um espaço ou no começo.
    const at = antes.lastIndexOf("@");
    const valido = at >= 0 && (at === 0 || /\s/.test(antes[at - 1]!)) && !/\s/.test(antes.slice(at + 1));
    if (!valido) {
      setMenu(null);
      return;
    }
    const consulta = antes.slice(at + 1);
    const n = ++pedidoArquivos.current;
    window.clearTimeout(timerArquivos.current);
    timerArquivos.current = window.setTimeout(() => {
      void chatApi
        .listFiles(acoes.project, consulta)
        .then((hits) => {
          // Resposta atrasada de uma consulta anterior: descarta.
          if (pedidoArquivos.current !== n) return;
          const items: MenuItem[] = hits.map((h) => ({
            label: h.is_dir ? `${h.path}/` : h.path,
            detail: "",
            hint: "",
            // Pasta termina em `/` e sem espaço, para o menu já listar o conteúdo dela.
            insert: h.is_dir ? `@${h.path}/` : `@${h.path} `,
            badge: h.is_dir ? "pasta" : "",
          }));
          setMenu(items.length === 0 ? null : { slash: false, start: at, end: cursor, items, sel: 0 });
        })
        .catch(() => undefined);
    }, 110);
  }, [comandos, acoes]);

  // Os comandos chegaram com o menu `/` aberto ("Carregando…"): refaz a lista.
  useEffect(() => {
    if (menu?.slash) atualizarMenu();
    // `menu?.slash` de propósito e não `menu`: reagir ao objeto inteiro entraria em laço.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [comandos]);

  const aceitar = useCallback(
    (i: number) => {
      const m = menu;
      const item = m?.items[i];
      const el = ta.current;
      if (!m || !item || !el) return;
      const valor = el.value;
      const start = Math.min(m.start, valor.length);
      const end = Math.min(m.end, valor.length);
      const proximo = valor.slice(0, start) + item.insert + valor.slice(end);
      const cursor = start + item.insert.length;
      setTexto(proximo);
      setMenu(null);
      requestAnimationFrame(() => {
        const e2 = ta.current;
        if (!e2) return;
        e2.value = proximo;
        e2.setSelectionRange(cursor, cursor);
        e2.focus();
        autosize();
        // Pasta escolhida: já mostra o conteúdo dela.
        if (proximo.slice(0, cursor).endsWith("/")) atualizarMenu();
      });
    },
    [menu, autosize, atualizarMenu],
  );

  /* ---- enviar ----------------------------------------------------------------------------- */
  /**
   * Limpa a caixa e entrega a mensagem. `agora = true` manda na hora (é o que o `Enter` faz,
   * mesmo com turno em andamento — quem decide se atende já ou termina o que está fazendo é o
   * próprio Claude); `agora = false` guarda para o fim do turno.
   */
  const despachar = useCallback(
    (agora: boolean) => {
      if (!texto.trim() && imagens.length === 0) return;
      const t = texto;
      const imgs = imagens;
      setTexto("");
      setImagens([]);
      setMenu(null);
      requestAnimationFrame(autosize);
      if (agora) acoes.submit(t, imgs);
      else acoes.enqueue(t, imgs);
    },
    [texto, imagens, autosize, acoes],
  );

  const enviar = useCallback(() => despachar(true), [despachar]);

  const trocarModo = useCallback(
    (m: string) => {
      if (m === "bypassPermissions" && !window.confirm("Modo bypass: o Claude roda qualquer ferramenta sem pedir permissão. Continuar?")) return;
      acoes.changeMode(m);
    },
    [acoes],
  );

  /* ---- teclado ---------------------------------------------------------------------------- */
  const onKeyDown = (e: React.KeyboardEvent<HTMLTextAreaElement>) => {
    if (menu) {
      if (e.key === "ArrowDown" || e.key === "ArrowUp") {
        e.preventDefault();
        const n = Math.max(1, menu.items.length);
        const sel = e.key === "ArrowDown" ? (menu.sel + 1) % n : (menu.sel + n - 1) % n;
        setMenu({ ...menu, sel });
        return;
      }
      if ((e.key === "Enter" || e.key === "Tab") && menu.items.length > 0 && !e.shiftKey) {
        e.preventDefault();
        aceitar(menu.sel);
        return;
      }
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        setMenu(null);
        return;
      }
    }
    if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
      e.preventDefault();
      enviar();
      return;
    }
    if (e.key === "Escape" && store.getState().busy) {
      e.preventDefault();
      acoes.interrupt();
      return;
    }
    if (e.key === "Tab" && e.shiftKey) {
      e.preventDefault();
      const ciclo = modeCycle(store.getState().bypassAllowed);
      const i = ciclo.indexOf(store.getState().mode);
      trocarModo(ciclo[(i + 1 + ciclo.length) % ciclo.length]!);
    }
  };

  const onPaste = (e: React.ClipboardEvent) => {
    const itens = e.clipboardData?.items;
    if (!itens) return;
    let pegou = false;
    for (const it of itens) {
      if (it.kind !== "file" || !it.type.startsWith("image/")) continue;
      const f = it.getAsFile();
      if (f) {
        lerImagem(f);
        pegou = true;
      }
    }
    // Só engole o `paste` quando havia imagem: colar texto continua normal.
    if (pegou) e.preventDefault();
  };

  /* ---- seletores -------------------------------------------------------------------------- */
  const modos: SegmentOption<string>[] = useMemo(() => {
    const ciclo = modeCycle(bypassAllowed);
    // Modo que o CLI reportou e não está no ciclo (`dontAsk`, `auto`): entra para não sumir.
    if (mode && !ciclo.includes(mode)) ciclo.push(mode);
    const icones: Record<string, typeof Shield> = {
      default: Shield,
      acceptEdits: ShieldCheck,
      plan: ClipboardList,
      bypassPermissions: ShieldAlert,
    };
    return ciclo.map((m) => ({ value: m, label: "", icon: icones[m] ?? Shield, title: `${modeLabel(m)} (Shift+Tab alterna)` }));
  }, [bypassAllowed, mode]);

  const opcoesModelo = useMemo(() => {
    const lista = models.filter((m) => m.value !== "default").map((m) => ({ value: m.value, label: m.display_name, title: `${m.description} ${m.resolved ?? ""}`.trim() }));
    // Modelo escolhido que não está na lista (sondagem ainda não voltou): aparece do mesmo jeito.
    if (model && !lista.some((m) => m.value === model)) lista.push({ value: model, label: model, title: "" });
    return [{ value: "", label: "Modelo padrão", title: "O modelo padrão da conta" }, ...lista];
  }, [models, model]);

  const opcoesEsforco = useMemo(() => {
    const niveis = models.find((m) => m.value === model)?.effort_levels;
    const lista = niveis && niveis.length > 0 ? niveis : ESFORCOS_PADRAO;
    return [{ value: "", label: "Esforço: auto" }, ...lista.map((l) => ({ value: l, label: `Esforço: ${l}` }))];
  }, [models, model]);

  /* ---- indicador de atividade -------------------------------------------------------------- */
  const atividade: string | null = useMemo(() => {
    if (!busy) return null;
    if (perms.length > 0) return "Aguardando sua resposta";
    if (status === "compacting") return "Compactando a conversa…";
    // `Agent`/`Task` é a chamada que DELEGA: o que interessa é quantos sub-agentes estão
    // trabalhando, não o nome interno da ferramenta (auditoria, P2).
    if (subagentesVivos > 0) return subagentesVivos === 1 ? "1 sub-agente trabalhando…" : `${subagentesVivos} sub-agentes trabalhando…`;
    if (ferramenta) return `Rodando ${ferramenta}…`;
    if (live?.thinking || (thinkingTokens > 0 && !live)) return thinkingTokens > 0 ? `Pensando… (~${thinkingTokens} tokens)` : "Pensando…";
    if (live) return "Escrevendo…";
    return "Pensando…";
  }, [busy, perms.length, status, ferramenta, live, thinkingTokens, subagentesVivos]);

  const vazio = !texto.trim() && imagens.length === 0;

  return (
    <div
      className="mx-auto flex w-full max-w-[928px] shrink-0 flex-col gap-1.5 px-5 pt-1.5 pb-3.5"
      onDragOver={(e) => {
        e.preventDefault();
        setArrastando(true);
      }}
      onDragLeave={() => setArrastando(false)}
      onDrop={(e) => {
        e.preventDefault();
        setArrastando(false);
        for (const f of e.dataTransfer?.files ?? []) lerImagem(f);
      }}
    >
      {/* Faixa de atividade: o que o Claude está fazendo, e o "Ir para o fim". O botão de rolar
          mora AQUI, fora da área que rola: flutuando sobre a conversa ele cobria o texto da
          mensagem embaixo dele (auditoria, P1). */}
      <AnimatePresence initial={false}>
        {(atividade || irAoFim) && (
          <motion.div
            initial={{ opacity: 0, y: 6 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: 4 }}
            transition={pop}
            className="flex min-h-7 items-center gap-2 px-1 text-sm text-fg-2"
          >
            {atividade && (
              <>
                <Loader2 size={13} className="shrink-0 animate-spin text-acc-text" aria-hidden />
                <span className="ellipsis min-w-0" role="status">
                  {atividade}
                </span>
                <span className="shrink-0 text-xs text-muted">Esc para interromper</span>
              </>
            )}
            <span className="flex-1" />
            {irAoFim && (
              <Button variant="secondary" size="xs" icon={ArrowDown} onClick={irAoFim} className="rounded-full">
                Ir para o fim
              </Button>
            )}
          </motion.div>
        )}
      </AnimatePresence>

      {/* Fila */}
      <AnimatePresence initial={false}>
        {fila.map((m, i) => (
          <motion.div
            key={m.id}
            initial={{ opacity: 0, x: -8 }}
            animate={{ opacity: 1, x: 0 }}
            exit={{ opacity: 0, height: 0 }}
            transition={{ ...snappy, delay: stagger(i) }}
            className="flex items-center gap-2 overflow-hidden rounded-md bg-surface-3 px-2 py-1 text-xs"
          >
            <Badge tone="neutral">na fila</Badge>
            <span className="ellipsis min-w-0 flex-1 text-fg-2" title="Será enviada quando o turno atual terminar">
              {m.text.trim() || `${m.images.length} imagem(ns)`}
            </span>
            <IconButton icon={X} label="Tirar da fila" size={20} onClick={() => acoes.dropFromQueue(m.id)} />
          </motion.div>
        ))}
      </AnimatePresence>

      {/* Caixa */}
      <div
        className={cn(
          "gborder relative flex flex-col rounded-xl border bg-surface-2 shadow-e2 transition-colors",
          arrastando ? "border-acc" : "border-line-strong",
        )}
        style={arrastando ? ({ boxShadow: "0 0 0 3px var(--acc-soft)" } as CSSProperties) : undefined}
      >
        {/* Menu de `/` e `@`: painel FLUTUANTE (não é item de lista rolável), logo `glass-3`
            está certo aqui. */}
        <AnimatePresence>
          {menu && (
            <motion.div
              variants={panelVariants}
              initial="initial"
              animate="animate"
              exit="exit"
              transition={pop}
              id={idMenu}
              role="listbox"
              aria-label={menu.slash ? "Comandos" : "Arquivos"}
              className="glass-3 absolute inset-x-0 bottom-[calc(100%+6px)] z-20 max-h-[320px] overflow-y-auto rounded-xl p-1"
            >
              {menu.items.length === 0 && <div className="px-2.5 py-2 text-xs text-muted">Carregando comandos…</div>}
              {menu.items.map((it, i) => (
                <div
                  key={`${it.label}-${i}`}
                  id={`${idMenu}-${i}`}
                  role="option"
                  aria-selected={i === menu.sel}
                  // `mousedown` e não `click`: o `blur` da caixa de texto fecharia o menu antes.
                  onMouseDown={(e) => {
                    e.preventDefault();
                    aceitar(i);
                  }}
                  onPointerEnter={() => setMenu((m) => (m ? { ...m, sel: i } : m))}
                  className={cn("flex min-w-0 cursor-pointer items-baseline gap-2 rounded-md px-2.5 py-1 text-sm", i === menu.sel && "bg-acc-soft")}
                >
                  <span className="ellipsis max-w-[60%] shrink-0 font-mono text-sm text-fg">{it.label}</span>
                  {it.hint && <span className="shrink-0 font-mono text-xs text-muted">{it.hint}</span>}
                  {it.badge && <Badge tone="neutral">{it.badge}</Badge>}
                  <span className="ellipsis min-w-0 flex-1 text-xs text-muted">{it.detail}</span>
                </div>
              ))}
            </motion.div>
          )}
        </AnimatePresence>

        {/* Miniaturas do que vai junto. Clicar abre o visualizador em tela cheia. */}
        <AnimatePresence initial={false}>
          {imagens.length > 0 && (
            <motion.div initial={{ opacity: 0, height: 0 }} animate={{ opacity: 1, height: "auto" }} exit={{ opacity: 0, height: 0 }} transition={pop} className="overflow-hidden">
              <div className="flex flex-wrap gap-2 px-3 pt-3">
                {paraVisualizador.map((_, i) => (
                  <div key={paraVisualizador[i]!.id} className="relative">
                    <Thumb images={paraVisualizador} index={i} size={64} />
                    <IconButton
                      icon={X}
                      label="Remover imagem"
                      size={18}
                      tone="ghost"
                      onClick={() => setImagens((v) => v.filter((_, j) => j !== i))}
                      className="absolute top-1 right-1 bg-surface-1/90 text-fg hover:bg-surface-1"
                    />
                  </div>
                ))}
              </div>
            </motion.div>
          )}
        </AnimatePresence>

        <textarea
          ref={ta}
          data-composer
          rows={1}
          aria-label="Mensagem para o Claude"
          /* Combobox (padrão ARIA 1.2): o foco fica na caixa e o item destacado do menu de `/` e
             `@` é anunciado por `aria-activedescendant`. Antes o leitor de tela não ouvia nada ao
             andar com as setas (auditoria, P2). */
          role="combobox"
          aria-autocomplete="list"
          aria-haspopup="listbox"
          aria-expanded={!!menu}
          aria-controls={menu ? idMenu : undefined}
          aria-activedescendant={menu && menu.items.length > 0 ? `${idMenu}-${menu.sel}` : undefined}
          value={texto}
          placeholder="Mensagem para o Claude. / para comandos, @ para arquivos, cole imagens."
          onChange={(e) => {
            setTexto(e.target.value);
            atualizarMenu();
          }}
          onClick={atualizarMenu}
          onKeyDown={onKeyDown}
          onPaste={onPaste}
          // Fecha o menu depois do clique num item (o `mousedown` dele chega primeiro).
          onBlur={() => window.setTimeout(() => setMenu(null), 150)}
          className="w-full resize-none bg-transparent px-3.5 pt-3 pb-1 text-base leading-snug text-fg outline-none placeholder:text-muted"
          style={{ minHeight: ALTURA_MIN, maxHeight: MAX_ALTURA }}
        />

        {/* Barra de controles, em DOIS grupos.
            - Esquerda (ajustes): encolhe. Os seletores de modelo e esforço cedem largura e cortam
              o texto antes de qualquer coisa quebrar de linha.
            - Direita (ações: Parar, Pôr na fila, Enviar): nunca encolhe nem muda de linha.
            Antes era uma linha só com `flex-wrap`, e a 900 px o "Enviar" caía para a linha de
            baixo, à esquerda, longe do "Parar" (auditoria, P1). */}
        <div className="flex items-center gap-1.5 px-2 pt-1 pb-2">
          <div className="flex min-w-0 flex-1 items-center gap-1.5">
            <Tooltip content={`${modeLabel(mode)}\nShift+Tab alterna o modo`} className="inline-flex shrink-0">
              {/* `md`, e não `sm`: no `sm` cada botão de modo tinha 29×17 px, abaixo dos 24×24 que
                  a WCAG pede para alvo de clique (auditoria, P1). */}
              <Segmented value={mode} onChange={trocarModo} options={modos} size="md" ariaLabel="Modo de permissão" className="*:min-h-6" />
            </Tooltip>
            <BarSelect value={model} onChange={acoes.changeModel} options={opcoesModelo} ariaLabel="Modelo" onOpen={acoes.loadCaps} className="min-w-[76px] shrink" />
            <BarSelect value={effort} onChange={acoes.changeEffort} options={opcoesEsforco} ariaLabel="Esforço de raciocínio" className="min-w-[76px] shrink" />
          <input
            ref={arquivo}
            type="file"
            accept={TIPOS_ACEITOS.join(",")}
            multiple
            className="hidden"
            onChange={(e) => {
              for (const f of e.target.files ?? []) lerImagem(f);
              e.target.value = "";
            }}
          />
            <Tooltip content="Anexar imagem (também dá para colar ou arrastar)" className="inline-flex shrink-0">
              <IconButton icon={ImagePlus} label="Anexar imagem" tone="outline" size={32} onClick={() => arquivo.current?.click()} />
            </Tooltip>
          </div>
          <div className="flex shrink-0 items-center gap-1.5">
          <AnimatePresence initial={false}>
            {busy && (
              <motion.div initial={{ opacity: 0, scale: 0.9 }} animate={{ opacity: 1, scale: 1 }} exit={{ opacity: 0, scale: 0.9 }} transition={snappy}>
                <Button variant="danger-outline" size="sm" icon={Square} onClick={acoes.interrupt} title="Interromper (Esc)">
                  Parar
                </Button>
              </motion.div>
            )}
          </AnimatePresence>
          {/* Enfileirar virou ação EXPLÍCITA e secundária: o `Enter` manda na hora. Só aparece
              quando há turno em andamento, que é quando a escolha existe. */}
          <AnimatePresence initial={false}>
            {(busy || starting) && (
              <motion.div initial={{ opacity: 0, scale: 0.9 }} animate={{ opacity: 1, scale: 1 }} exit={{ opacity: 0, scale: 0.9 }} transition={snappy}>
                <Tooltip content={"Pôr na fila\nGuarda a mensagem e manda sozinho quando este turno acabar."}>
                  <IconButton icon={ListPlus} label="Pôr na fila" tone="outline" size={32} disabled={vazio} onClick={() => despachar(false)} />
                </Tooltip>
              </motion.div>
            )}
          </AnimatePresence>
          <Button variant="primary" size="sm" icon={Send} disabled={vazio} onClick={enviar}>
            Enviar
          </Button>
          </div>
        </div>
      </div>
    </div>
  );
}

/** Foca a caixa de texto do composer desta aba (ao voltar para a aba, ou após uma permissão). */
export function focusComposer(root: HTMLElement | null): void {
  root?.querySelector<HTMLTextAreaElement>("textarea[data-composer]")?.focus();
}
