//! Pedidos de permissão inline no fim do chat:
//! - ferramenta: Permitir / Permitir sempre (mostrando a sugestão) / Negar com motivo;
//! - plano (ExitPlanMode): plano renderizado, aprovar (aceitando edições ou manual) ou
//!   continuar planejando com comentário;
//! - perguntas (AskUserQuestion): cartões de opções, multiSelect, "Outro" e preview em monospace.
//!
//! Atalhos (quando a aba está visível e o foco não está numa caixa de texto): `1`, `2`, `3`
//! escolhem as ações na ordem dos botões; `Enter` confirma; `Esc` nega e para.

use super::transcript::tool_icon;
use super::types::PermissionView;
use super::{api, Chat};
use leptos::ev;
use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde_json::{json, Value};
use wasm_bindgen::JsCast;

/// Manda a decisão e tira o pedido da tela quando o backend confirmar.
fn respond(chat: Chat, request_id: String, decision: Value) {
    spawn_local(async move {
        match api::permission(&chat.tab_key.get_value(), &request_id, decision).await {
            Ok(()) => {
                let _ = chat.perms.try_update(|p| p.retain(|x| x.request_id != request_id));
            }
            Err(e) => chat.ctx.error(format!("Permissão: {e}")),
        }
    });
}

/// O foco está num campo de texto? (Aí os atalhos de número não valem.)
fn typing(e: &web_sys::KeyboardEvent) -> bool {
    e.target()
        .and_then(|t| t.dyn_into::<web_sys::Element>().ok())
        .is_some_and(|el| matches!(el.tag_name().as_str(), "TEXTAREA" | "INPUT" | "SELECT"))
}

/// Registra os atalhos do cartão `request_id`. Só vale para o primeiro pedido pendente da aba visível.
fn shortcuts(chat: Chat, request_id: StoredValue<String>, f: impl Fn(&web_sys::KeyboardEvent) -> bool + 'static) {
    let h = window_event_listener(ev::keydown, move |e: web_sys::KeyboardEvent| {
        if !chat.visible_untracked() || e.default_prevented() || e.ctrl_key() || e.alt_key() || e.meta_key() {
            return;
        }
        let first = chat.perms.try_with_untracked(|p| p.first().map(|p| p.request_id.clone())).flatten();
        if first.as_deref() != Some(request_id.get_value().as_str()) {
            return;
        }
        if f(&e) {
            e.prevent_default();
            e.stop_propagation();
        }
    });
    on_cleanup(move || h.remove());
}

/// Todos os pedidos pendentes da aba.
#[component]
pub fn PermissionPanel(chat: Chat) -> impl IntoView {
    view! {
        <For each=move || chat.perms.get() key=|p| p.request_id.clone() let:p>
            {match p.kind.as_str() {
                "plan" => view! { <PlanCard chat=chat p=p /> }.into_any(),
                "question" => view! { <QuestionCard chat=chat p=p /> }.into_any(),
                _ => view! { <ToolPermission chat=chat p=p /> }.into_any(),
            }}
        </For>
    }
}

#[component]
fn ToolPermission(chat: Chat, p: PermissionView) -> impl IntoView {
    let rid = StoredValue::new(p.request_id.clone());
    let deny_open = RwSignal::new(false);
    let reason = RwSignal::new(String::new());
    let reason_ref = NodeRef::<html::Textarea>::new();
    let act = move |d: Value| respond(chat, rid.get_value(), d);
    let has_always = p.can_always && !p.suggestions.is_empty();
    let open_deny = move || {
        deny_open.set(true);
        request_animation_frame(move || {
            if let Some(el) = reason_ref.get_untracked() {
                let _ = el.focus();
            }
        });
    };
    let deny = move || {
        let msg = reason.get_untracked();
        act(json!({ "type": "deny", "message": msg }));
    };
    shortcuts(chat, rid, move |e| {
        if typing(e) {
            // Na caixa de motivo: Enter nega com o motivo, Esc fecha a caixa.
            if deny_open.get_untracked() && e.key() == "Enter" && !e.shift_key() {
                deny();
                return true;
            }
            if deny_open.get_untracked() && e.key() == "Escape" {
                deny_open.set(false);
                return true;
            }
            return false;
        }
        match e.key().as_str() {
            "1" | "Enter" => act(json!({ "type": "allow" })),
            "2" if has_always => act(json!({ "type": "allow_always" })),
            "3" => open_deny(),
            "Escape" => act(json!({ "type": "deny" })),
            _ => return false,
        }
        true
    });

    let always_label = match p.suggestions.as_slice() {
        [one] => one.clone(),
        _ => "Permitir sempre".into(),
    };
    let suggestions = p.suggestions.clone();
    let heading = p.title.clone().unwrap_or_else(|| format!("Permitir {}?", p.display_name));
    view! {
        <div class="perm-card" class:no=p.default_to_no>
            <div class="perm-head">
                <span class="tool-icon">{tool_icon(&p.tool_name)}</span>
                <strong>{heading}</strong>
                <span class="tool-summary" title=p.summary.clone()>{p.summary.clone()}</span>
                {p.agent_id.clone().map(|a| view! { <span class="badge subtle" title=a>"sub-agente"</span> })}
            </div>
            {p.description.clone().filter(|d| *d != p.summary).map(|d| view! { <div class="perm-desc">{d}</div> })}
            {p.decision_reason.clone().map(|d| view! { <div class="perm-desc muted">{d}</div> })}
            {p.blocked_path.clone().map(|b| view! { <div class="perm-desc muted">"Caminho: " <code>{b}</code></div> })}
            <div class="perm-input" inner_html=p.input_html.clone()></div>
            <div class="perm-actions">
                <button class="btn" on:click=move |_| act(json!({ "type": "allow" }))>
                    <kbd>"1"</kbd>
                    "Permitir"
                </button>
                {has_always
                    .then(|| {
                        view! {
                            <button class="btn ghost" title=suggestions.join("\n") on:click=move |_| act(json!({ "type": "allow_always" }))>
                                <kbd>"2"</kbd>
                                {always_label.clone()}
                            </button>
                        }
                    })}
                <button class="btn ghost danger" on:click=move |_| if deny_open.get_untracked() { deny_open.set(false) } else { open_deny() }>
                    <kbd>"3"</kbd>
                    "Negar…"
                </button>
            </div>
            {(has_always && p.suggestions.len() > 1)
                .then(|| {
                    view! {
                        <ul class="perm-sugg">
                            {p.suggestions.iter().map(|s| view! { <li>{s.clone()}</li> }).collect_view()}
                        </ul>
                    }
                })}
            <Show when=move || deny_open.get()>
                <div class="perm-deny">
                    <textarea
                        node_ref=reason_ref
                        rows="2"
                        placeholder="O que o Claude deve fazer diferente? (opcional; Enter envia)"
                        prop:value=move || reason.get()
                        on:input=move |e| reason.set(event_target_value(&e))
                    ></textarea>
                    <div class="row">
                        <button class="btn danger sm" on:click=move |_| deny()>"Negar e explicar"</button>
                        <button class="btn ghost sm" on:click=move |_| act(json!({ "type": "deny" }))>"Negar e parar (Esc)"</button>
                    </div>
                </div>
            </Show>
        </div>
    }
}

#[component]
fn PlanCard(chat: Chat, p: PermissionView) -> impl IntoView {
    let rid = StoredValue::new(p.request_id.clone());
    let keep_open = RwSignal::new(false);
    let comment = RwSignal::new(String::new());
    let comment_ref = NodeRef::<html::Textarea>::new();
    let act = move |d: Value| respond(chat, rid.get_value(), d);
    let open_keep = move || {
        keep_open.set(true);
        request_animation_frame(move || {
            if let Some(el) = comment_ref.get_untracked() {
                let _ = el.focus();
            }
        });
    };
    let keep = move || act(json!({ "type": "keep_planning", "comment": comment.get_untracked() }));
    shortcuts(chat, rid, move |e| {
        if typing(e) {
            if keep_open.get_untracked() && e.key() == "Enter" && !e.shift_key() {
                keep();
                return true;
            }
            return false;
        }
        match e.key().as_str() {
            "1" => act(json!({ "type": "approve_plan", "mode": "acceptEdits" })),
            "2" => act(json!({ "type": "approve_plan", "mode": "default" })),
            "3" => open_keep(),
            "Escape" => act(json!({ "type": "keep_planning" })),
            _ => return false,
        }
        true
    });
    let html = p.plan_html.clone().unwrap_or_else(|| p.input_html.clone());
    view! {
        <div class="perm-card plan">
            <div class="perm-head">
                <span class="tool-icon">"▤"</span>
                <strong>"Plano pronto para revisão"</strong>
                {p.plan_file.clone().map(|f| view! { <span class="tool-summary" title=f.clone()>{f.clone()}</span> })}
            </div>
            <div class="prose plan-body" inner_html=html></div>
            <div class="perm-actions">
                <button class="btn" on:click=move |_| act(json!({ "type": "approve_plan", "mode": "acceptEdits" }))>
                    <kbd>"1"</kbd>
                    "Aprovar e aceitar edições"
                </button>
                <button class="btn ghost" on:click=move |_| act(json!({ "type": "approve_plan", "mode": "default" }))>
                    <kbd>"2"</kbd>
                    "Aprovar (aprovar cada edição)"
                </button>
                <button class="btn ghost" on:click=move |_| if keep_open.get_untracked() { keep_open.set(false) } else { open_keep() }>
                    <kbd>"3"</kbd>
                    "Continuar planejando…"
                </button>
            </div>
            <Show when=move || keep_open.get()>
                <div class="perm-deny">
                    <textarea
                        node_ref=comment_ref
                        rows="2"
                        placeholder="Comentário para o Claude ajustar o plano (opcional; Enter envia)"
                        prop:value=move || comment.get()
                        on:input=move |e| comment.set(event_target_value(&e))
                    ></textarea>
                    <div class="row">
                        <button class="btn sm" on:click=move |_| keep()>"Enviar e continuar planejando"</button>
                    </div>
                </div>
            </Show>
        </div>
    }
}

/// Uma pergunta do AskUserQuestion.
#[derive(Clone)]
struct Question {
    question: String,
    header: String,
    multi: bool,
    options: Vec<(String, String, Option<String>)>,
    sel: RwSignal<Vec<String>>,
    other_on: RwSignal<bool>,
    other: RwSignal<String>,
    /// Opção cujo preview está à mostra (hover ou seleção).
    preview: RwSignal<Option<String>>,
}

impl Question {
    /// Resposta no formato do CLI: rótulos juntos com ", " e o texto de "Outro" no fim.
    fn answer(&self) -> String {
        let mut parts = self.sel.get_untracked();
        let other = self.other.get_untracked();
        if self.other_on.get_untracked() && !other.trim().is_empty() {
            parts.push(other.trim().to_string());
        }
        parts.join(", ")
    }

    fn pick(&self, label: &str) {
        let label = label.to_string();
        if self.multi {
            self.sel.update(|s| {
                if let Some(i) = s.iter().position(|x| *x == label) {
                    s.remove(i);
                } else {
                    s.push(label.clone());
                }
            });
        } else {
            self.sel.set(vec![label.clone()]);
            self.other_on.set(false);
        }
        self.preview.set(Some(label));
    }
}

fn parse_questions(input: &Value) -> Vec<Question> {
    let str_of = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    input
        .get("questions")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|q| Question {
            question: str_of(q, "question"),
            header: str_of(q, "header"),
            multi: q.get("multiSelect").and_then(Value::as_bool).unwrap_or(false),
            options: q
                .get("options")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|o| (str_of(o, "label"), str_of(o, "description"), o.get("preview").and_then(Value::as_str).map(String::from)))
                .collect(),
            sel: RwSignal::new(vec![]),
            other_on: RwSignal::new(false),
            other: RwSignal::new(String::new()),
            preview: RwSignal::new(None),
        })
        .collect()
}

#[component]
fn QuestionCard(chat: Chat, p: PermissionView) -> impl IntoView {
    let rid = StoredValue::new(p.request_id.clone());
    let qs = StoredValue::new(parse_questions(&p.input));
    let complete = move || qs.with_value(|qs| qs.iter().all(|q| !q.answer().is_empty()));
    // `complete` lê sem rastrear; este memo rastreia as seleções para habilitar o botão.
    let ready = Memo::new(move |_| {
        qs.with_value(|qs| {
            qs.iter().all(|q| {
                let sel = q.sel.get();
                let other = q.other_on.get() && !q.other.get().trim().is_empty();
                !sel.is_empty() || other
            })
        })
    });
    let submit = move || {
        if !complete() {
            chat.ctx.error("Responda todas as perguntas antes de enviar.");
            return;
        }
        let answers: Vec<(String, String)> = qs.with_value(|qs| qs.iter().map(|q| (q.question.clone(), q.answer())).collect());
        respond(chat, rid.get_value(), json!({ "type": "answers", "answers": answers }));
    };
    let decline = move || respond(chat, rid.get_value(), json!({ "type": "deny" }));
    shortcuts(chat, rid, move |e| {
        if typing(e) {
            return false;
        }
        let key = e.key();
        if key == "Enter" {
            submit();
            return true;
        }
        if key == "Escape" {
            decline();
            return true;
        }
        // Números escolhem opções da primeira pergunta ainda sem resposta (ou da última).
        if let Ok(n) = key.parse::<usize>() {
            return qs.with_value(|qs| {
                let q = qs.iter().find(|q| q.answer().is_empty()).or(qs.last());
                match q.and_then(|q| q.options.get(n.wrapping_sub(1)).map(|o| (q, o.0.clone()))) {
                    Some((q, label)) => {
                        q.pick(&label);
                        true
                    }
                    None => false,
                }
            });
        }
        false
    });

    let multi_q = qs.with_value(|q| q.len() > 1);
    view! {
        <div class="perm-card question">
            <div class="perm-head">
                <span class="tool-icon">"?"</span>
                <strong>{if multi_q { "O Claude tem algumas perguntas" } else { "O Claude tem uma pergunta" }}</strong>
            </div>
            {qs
                .get_value()
                .into_iter()
                .map(|q| {
                    let q2 = q.clone();
                    let preview_of = {
                        let q = q.clone();
                        move || {
                            if q.other_on.get() && !q.multi {
                                return None;
                            }
                            let cur = q.preview.get().or_else(|| q.sel.get().last().cloned());
                            cur.and_then(|l| q.options.iter().find(|o| o.0 == l).and_then(|o| o.2.clone()))
                        }
                    };
                    view! {
                        <div class="q-block">
                            <div class="q-title">
                                {(!q.header.is_empty()).then(|| view! { <span class="badge subtle">{q.header.clone()}</span> })}
                                <span>{q.question.clone()}</span>
                                {q.multi.then(|| view! { <span class="muted small">"(escolha uma ou mais)"</span> })}
                            </div>
                            <div class="q-options">
                                {q
                                    .options
                                    .iter()
                                    .enumerate()
                                    .map(|(i, (label, desc, _))| {
                                        let (qa, qb, qc) = (q.clone(), q.clone(), q.clone());
                                        let (la, lb, lc) = (label.clone(), label.clone(), label.clone());
                                        view! {
                                            <button
                                                class="q-opt"
                                                class:on=move || qa.sel.get().contains(&la)
                                                on:click=move |_| qb.pick(&lb)
                                                on:mouseenter=move |_| qc.preview.set(Some(lc.clone()))
                                            >
                                                <span class="q-key">{i + 1}</span>
                                                <span class="q-text">
                                                    <span class="q-label">{label.clone()}</span>
                                                    {(!desc.is_empty()).then(|| view! { <span class="q-desc">{desc.clone()}</span> })}
                                                </span>
                                            </button>
                                        }
                                    })
                                    .collect_view()}
                                {
                                    let (qa, qb) = (q2.clone(), q2.clone());
                                    view! {
                                        <button
                                            class="q-opt other"
                                            class:on=move || qa.other_on.get()
                                            on:click=move |_| {
                                                let on = !qb.other_on.get_untracked();
                                                qb.other_on.set(on);
                                                qb.preview.set(None);
                                                if on && !qb.multi {
                                                    qb.sel.set(vec![]);
                                                }
                                            }
                                        >
                                            <span class="q-key">"…"</span>
                                            <span class="q-text"><span class="q-label">"Outro"</span></span>
                                        </button>
                                    }
                                }
                            </div>
                            {
                                let (qa, qb) = (q2.clone(), q2.clone());
                                view! {
                                    <Show when=move || qa.other_on.get()>
                                        <input
                                            class="q-other"
                                            placeholder="Sua resposta"
                                            prop:value={
                                                let q = qb.clone();
                                                move || q.other.get()
                                            }
                                            on:input={
                                                let q = qb.clone();
                                                move |e| q.other.set(event_target_value(&e))
                                            }
                                        />
                                    </Show>
                                }
                            }
                            {move || preview_of().map(|pv| view! { <pre class="q-preview">{pv}</pre> })}
                        </div>
                    }
                })
                .collect_view()}
            <div class="perm-actions">
                <button class="btn" disabled=move || !ready.get() on:click=move |_| submit()>
                    <kbd>"Enter"</kbd>
                    "Responder"
                </button>
                <button class="btn ghost" on:click=move |_| decline()>
                    <kbd>"Esc"</kbd>
                    "Recusar"
                </button>
            </div>
        </div>
    }
}
