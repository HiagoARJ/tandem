//! Exibição dos itens do chat (histórico e ao vivo): mensagens, thinking colapsável,
//! cards de ferramenta e avisos. [`ItemView`] renderiza um [`Item`] já pronto (HTML sanitizado
//! pelo backend); [`TranscriptList`] mostra uma lista com "carregar anteriores".

use super::types::Entry;
use crate::app::AppCtx;
use crate::types::{Item, SubagentInfo, SubagentRef, TabKind, ToolResult};
use crate::util::{full_time, rel_time};
use leptos::prelude::*;

/// Quantos itens aparecem de início (os mais recentes).
const INITIAL: usize = 200;
/// Acima disso a saída da ferramenta aparece cortada, com "ver mais".
const CLAMP_CHARS: usize = 1_400;
const CLAMP_LINES: usize = 14;

/// Assinatura barata de um item (para a chave do `<For>`): muda quando o conteúdo muda.
pub fn signature(it: &Item) -> (u8, usize) {
    match it {
        Item::User { html, .. } => (0, html.len()),
        Item::Assistant { html, .. } => (1, html.len()),
        Item::Thinking { html, .. } => (2, html.len()),
        Item::Tool { input_html, result, summary, .. } => {
            (3, input_html.len() + summary.len() * 7 + result.as_ref().map_or(0, |r| r.html.len() + 1 + r.is_error as usize))
        }
        Item::System { html, .. } => (4, html.len()),
    }
}

/// Lista de itens (as entradas mais recentes primeiro na tela, com "carregar anteriores").
/// `subagents`: transcrições de sub-agente da conversa, para ligar os cards `Task` a elas.
#[component]
pub fn TranscriptList(
    #[prop(into)] entries: Signal<Vec<Entry>>,
    #[prop(into)] busy: Signal<bool>,
    #[prop(into, optional)] subagents: Signal<Vec<SubagentInfo>>,
) -> impl IntoView {
    let limit = RwSignal::new(INITIAL);
    let total = move || entries.with(|i| i.len());
    let shown = move || {
        let lim = limit.get();
        entries.with(|i| {
            let start = i.len().saturating_sub(lim);
            i[start..].to_vec()
        })
    };
    view! {
        <div class="transcript">
            {move || {
                let hidden = total().saturating_sub(limit.get());
                (hidden > 0)
                    .then(|| {
                        view! {
                            <button class="more center" on:click=move |_| limit.update(|l| *l += INITIAL)>
                                {format!("carregar anteriores ({hidden})")}
                            </button>
                        }
                    })
            }}
            <For each=shown key=|e| (e.key.clone(), signature(&e.item)) let:e>
                <ItemView item=e.item busy=busy subagents=subagents />
            </For>
        </div>
    }
}

/// Ícone (texto) de cada ferramenta.
pub fn tool_icon(name: &str) -> &'static str {
    match name {
        "Bash" | "BashOutput" | "KillShell" => "$",
        "PowerShell" => "PS",
        "Read" => "◧",
        "Edit" | "MultiEdit" | "NotebookEdit" => "✎",
        "Write" => "＋",
        "Grep" | "Glob" | "ToolSearch" => "⌕",
        "WebFetch" => "⇣",
        "WebSearch" => "◍",
        "Task" | "Agent" => "◈",
        "TodoWrite" => "☑",
        "Skill" => "★",
        "ExitPlanMode" => "▤",
        "AskUserQuestion" => "?",
        n if n.starts_with("mcp__") => "⧉",
        _ => "⚙",
    }
}

/// Nome curto para MCP (`mcp__servidor__ferramenta` -> `servidor · ferramenta`).
fn tool_label(name: &str) -> String {
    match name.strip_prefix("mcp__") {
        Some(rest) => rest.replacen("__", " · ", 1),
        None => name.to_string(),
    }
}

/// Meta da mensagem: autor e hora (a hora só aparece no hover, com data completa no tooltip).
fn meta(who: &'static str, ts: Option<String>, model: Option<String>) -> impl IntoView {
    view! {
        <div class="msg-meta">
            <span class="who">{who}</span>
            {model.map(|m| view! { <span class="model">{m}</span> })}
            <span class="when" title=full_time(ts.as_deref())>{rel_time(ts.as_deref())}</span>
        </div>
    }
}

#[component]
fn ToolOutput(r: ToolResult) -> impl IntoView {
    let long = r.html.len() > CLAMP_CHARS || r.html.matches('\n').count() > CLAMP_LINES;
    let expanded = RwSignal::new(false);
    view! {
        <div class="tool-result" class:error=r.is_error>
            <div class="tool-label">{if r.is_error { "erro" } else { "resultado" }}</div>
            <div class="tool-out" class:clamp=move || long && !expanded.get() inner_html=r.html></div>
            {long
                .then(|| {
                    view! {
                        <button class="more" on:click=move |_| expanded.update(|e| *e = !*e)>
                            {move || if expanded.get() { "ver menos" } else { "ver mais" }}
                        </button>
                    }
                })}
            {r.truncated.then(|| view! { <div class="muted small">"(saída cortada pelo app)"</div> })}
        </div>
    }
}

/// Botões "abrir transcrição" dos sub-agentes de uma chamada `Task`. Cada um abre uma aba
/// somente leitura ([`crate::chat::subagent::SubagentView`]); as transcrições podem ter
/// megabytes, então não entram no card.
#[component]
fn SubagentLinks(list: Vec<SubagentInfo>) -> impl IntoView {
    let ctx = AppCtx::get();
    view! {
        <div class="subagent-links">
            {list
                .into_iter()
                .map(|s| {
                    let label = s.label();
                    let (path, open_label) = (s.path.clone(), label.clone());
                    let tip = format!("{} linha(s) · {:.1} MB · {}", s.messages, s.size as f64 / 1_048_576.0, if s.finished { "terminou" } else { "em andamento" });
                    view! {
                        <button
                            class="btn ghost xs"
                            title=tip
                            on:click=move |_| {
                                ctx.open(TabKind::Subagent(SubagentRef { path: path.clone(), label: open_label.clone() }));
                            }
                        >
                            {format!("◈ abrir transcrição do sub-agente · {label}")}
                        </button>
                    }
                })
                .collect_view()}
        </div>
    }
}

#[component]
pub fn ItemView(
    item: Item,
    #[prop(into, optional)] busy: Signal<bool>,
    #[prop(into, optional)] subagents: Signal<Vec<SubagentInfo>>,
) -> impl IntoView {
    match item {
        Item::User { ts, html, images, .. } => view! {
            <div class="msg user">
                {meta("Você", ts, None)}
                <div class="bubble prose" inner_html=html></div>
                {(images > 0).then(|| view! { <div class="chip">{format!("{images} imagem(ns) anexada(s)")}</div> })}
            </div>
        }
        .into_any(),
        Item::Assistant { ts, html, model, .. } => view! {
            <div class="msg assistant">
                {meta("Claude", ts, model)}
                <div class="prose" inner_html=html></div>
            </div>
        }
        .into_any(),
        Item::Thinking { html, ts, .. } => view! {
            <details class="thinking">
                <summary>
                    "Pensamento"
                    <span class="when" title=full_time(ts.as_deref())>{rel_time(ts.as_deref())}</span>
                </summary>
                <div class="prose" inner_html=html></div>
            </details>
        }
        .into_any(),
        Item::Tool { id, name, summary, input_html, result, ts } => {
            // Sub-agentes desta chamada `Task` (ligados pelo `tool_use_id` do `.meta.json`).
            let has_sub = subagents.with_untracked(|l| l.iter().any(|s| s.tool_use_id == id));
            let mine = Memo::new(move |_| subagents.with(|l| l.iter().filter(|s| s.tool_use_id == id).cloned().collect::<Vec<_>>()));
            let has_result = result.is_some();
            let status = match &result {
                None => "pending",
                Some(ToolResult { is_error: true, .. }) => "error",
                Some(_) => "ok",
            };
            // Diffs e listas de tarefas começam abertos (é o que mais interessa ver). O plano e as
            // perguntas já aparecem no cartão de decisão, então o card deles fica fechado.
            let no_input = input_html.is_empty();
            // Cards com sub-agente também começam abertos, senão o link para a transcrição fica escondido.
            let open = input_html.contains("class=\"diff\"") || name == "TodoWrite" || has_sub;
            let label = tool_label(&name);
            let icon = tool_icon(&name);
            view! {
                <details class=format!("tool {status}") open=open>
                    <summary>
                        <span class="tool-icon">{icon}</span>
                        <span class="tool-name">{label}</span>
                        <span class="tool-summary" title=summary.clone()>{summary.clone()}</span>
                        <span class="tool-state" title=full_time(ts.as_deref())>
                            {move || match status {
                                "ok" => "✓".into_any(),
                                "error" => "✕".into_any(),
                                _ if busy.get() => view! { <span class="spinner"></span> }.into_any(),
                                _ => "…".into_any(),
                            }}
                        </span>
                    </summary>
                    <div class="tool-body">
                        {(!input_html.is_empty()).then(|| view! { <div class="tool-input" inner_html=input_html></div> })}
                        {move || {
                            let list = mine.get();
                            (!list.is_empty()).then(|| view! { <SubagentLinks list=list /> })
                        }}
                        {result.map(|r| view! { <ToolOutput r=r /> })}
                        {(!has_result && no_input).then(|| view! { <div class="muted small">"preparando…"</div> })}
                    </div>
                </details>
            }
            .into_any()
        }
        Item::System { level, html, ts } => {
            if level == "compact" && html.len() > 300 {
                // Resumo de compactação: colapsado.
                view! {
                    <details class="sys compact">
                        <summary>"Conversa compactada (resumo)"</summary>
                        <div class="prose" inner_html=html></div>
                    </details>
                }
                .into_any()
            } else {
                view! { <div class=format!("sys {level}") title=full_time(ts.as_deref()) inner_html=html></div> }.into_any()
            }
        }
    }
}
