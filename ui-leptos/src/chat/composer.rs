//! Composer do chat: caixa de texto que cresce, menus de `/comandos` e `@arquivos`,
//! imagens (colar, arrastar ou anexar) com miniatura, seletores de modo/modelo/esforço,
//! indicador de atividade, botão parar e fila de mensagens.
//!
//! Teclas: `Enter` envia, `Shift+Enter` quebra linha, `Esc` interrompe o turno (ou fecha o menu),
//! `Shift+Tab` alterna o modo de permissão, setas + `Enter`/`Tab` escolhem no menu.

use super::types::{ImageAtt, ModelView};
use super::{api, Chat};
use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;
use std::time::Duration;
use wasm_bindgen::prelude::*;
use wasm_bindgen::JsCast;

/// Tamanho máximo de imagem aceito pela API (base64 já conta).
const MAX_IMAGE_BYTES: usize = 5 * 1024 * 1024;
/// Altura máxima da caixa de texto antes de rolar.
const MAX_HEIGHT_PX: i32 = 280;
const DEFAULT_EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

#[derive(Debug, Clone, PartialEq)]
struct MenuItem {
    label: String,
    detail: String,
    hint: String,
    insert: String,
    badge: &'static str,
}

/// Menu aberto: substitui o texto entre `start` e `end` (bytes) pelo item escolhido.
#[derive(Debug, Clone, PartialEq)]
struct Menu {
    slash: bool,
    start: usize,
    end: usize,
    items: Vec<MenuItem>,
    sel: usize,
}

fn utf16_to_byte(s: &str, u: usize) -> usize {
    let mut n = 0;
    for (i, c) in s.char_indices() {
        if n >= u {
            return i;
        }
        n += c.len_utf16();
    }
    s.len()
}

fn byte_to_utf16(s: &str, b: usize) -> u32 {
    s[..b.min(s.len())].encode_utf16().count() as u32
}

/// Modos de permissão na ordem do `Shift+Tab`.
fn mode_cycle(bypass: bool) -> Vec<&'static str> {
    let mut v = vec!["default", "acceptEdits", "plan"];
    if bypass {
        v.push("bypassPermissions");
    }
    v
}

pub fn mode_label(m: &str) -> &'static str {
    match m {
        "default" | "manual" => "Pedir permissão",
        "acceptEdits" => "Aceitar edições",
        "plan" => "Plan mode",
        "bypassPermissions" => "Bypass (sem permissões)",
        "dontAsk" => "Não perguntar",
        "auto" => "Automático",
        _ => "Modo",
    }
}

/// Lê um arquivo de imagem como base64 e anexa.
fn read_image(chat: Chat, images: RwSignal<Vec<ImageAtt>>, file: web_sys::File) {
    let media_type = file.type_();
    if !media_type.starts_with("image/") {
        return;
    }
    if !matches!(media_type.as_str(), "image/png" | "image/jpeg" | "image/gif" | "image/webp") {
        chat.ctx.error(format!("Formato de imagem não suportado: {media_type}"));
        return;
    }
    if file.size() as usize > MAX_IMAGE_BYTES * 3 / 4 {
        chat.ctx.error("Imagem grande demais (máx. ~3,7 MB).");
        return;
    }
    let Ok(reader) = web_sys::FileReader::new() else { return };
    let r2 = reader.clone();
    let name = file.name();
    let cb = Closure::once_into_js(move |_e: web_sys::Event| {
        let Some(url) = r2.result().ok().and_then(|v| v.as_string()) else { return };
        let Some((_, data)) = url.split_once(",") else { return };
        let att = ImageAtt { media_type, data: data.to_string(), url: url.clone(), name };
        let _ = images.try_update(|v| v.push(att));
    });
    reader.set_onload(Some(cb.unchecked_ref()));
    let _ = reader.read_as_data_url(&file);
}

#[component]
pub fn Composer(chat: Chat) -> impl IntoView {
    let text = RwSignal::new(String::new());
    let images = RwSignal::new(Vec::<ImageAtt>::new());
    let menu = RwSignal::new(None::<Menu>);
    let dragging = RwSignal::new(false);
    let ta = NodeRef::<html::Textarea>::new();
    let file_input = NodeRef::<html::Input>::new();
    // Contador para descartar respostas atrasadas do `list_files`.
    let file_req = StoredValue::new(0u32);

    let autosize = move || {
        if let Some(el) = ta.get_untracked() {
            let st = web_sys::HtmlElement::style(&el);
            let _ = st.set_property("height", "auto");
            let h = el.scroll_height().min(MAX_HEIGHT_PX);
            let _ = st.set_property("height", &format!("{}px", h.max(44)));
        }
    };

    // Recalcula o menu a partir do texto e da posição do cursor.
    let update_menu = move || {
        let Some(el) = ta.get_untracked() else { return };
        let value = el.value();
        let caret = utf16_to_byte(&value, el.selection_start().ok().flatten().unwrap_or(0) as usize);
        let before = &value[..caret];
        // `/comando` no começo da mensagem.
        if value.starts_with('/') && !before.contains(char::is_whitespace) {
            let q = before[1..].to_lowercase();
            if chat.commands.with_untracked(|c| c.is_empty()) {
                chat.load_caps();
            }
            let mut items: Vec<(i32, MenuItem)> = chat.commands.with_untracked(|cmds| {
                cmds.iter()
                    .filter_map(|c| {
                        let n = c.name.to_lowercase();
                        let score = if n.starts_with(&q) {
                            3
                        } else if n.contains(&q) {
                            2
                        } else if !q.is_empty() && c.description.to_lowercase().contains(&q) {
                            1
                        } else {
                            return None;
                        };
                        Some((
                            score,
                            MenuItem {
                                label: format!("/{}", c.name),
                                detail: c.description.clone(),
                                hint: c.argument_hint.clone(),
                                insert: format!("/{} ", c.name),
                                badge: if c.kind == "skill" { "skill" } else { "" },
                            },
                        ))
                    })
                    .collect()
            });
            items.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.label.len().cmp(&b.1.label.len())));
            let items: Vec<MenuItem> = items.into_iter().map(|x| x.1).take(14).collect();
            if items.is_empty() && !chat.commands.with_untracked(|c| c.is_empty()) {
                menu.set(None);
            } else {
                menu.set(Some(Menu { slash: true, start: 0, end: caret, items, sel: 0 }));
            }
            return;
        }
        // `@arquivo` em qualquer lugar (depois de espaço ou no começo).
        let at = before.rfind('@').filter(|&p| (p == 0 || before[..p].ends_with(char::is_whitespace)) && !before[p + 1..].contains(char::is_whitespace));
        let Some(p) = at else {
            menu.set(None);
            return;
        };
        let query = before[p + 1..].to_string();
        let n = file_req.get_value() + 1;
        file_req.set_value(n);
        let cwd = chat.project.get_value();
        set_timeout(
            move || {
                if file_req.get_value() != n {
                    return;
                }
                spawn_local(async move {
                    let Ok(hits) = api::list_files(&cwd, &query).await else { return };
                    if file_req.get_value() != n {
                        return;
                    }
                    let items: Vec<MenuItem> = hits
                        .into_iter()
                        .map(|h| MenuItem {
                            label: if h.is_dir { format!("{}/", h.path) } else { h.path.clone() },
                            detail: String::new(),
                            hint: String::new(),
                            insert: if h.is_dir { format!("@{}/", h.path) } else { format!("@{} ", h.path) },
                            badge: if h.is_dir { "pasta" } else { "" },
                        })
                        .collect();
                    let _ = menu.try_set(if items.is_empty() { None } else { Some(Menu { slash: false, start: p, end: caret, items, sel: 0 }) });
                });
            },
            Duration::from_millis(110),
        );
    };

    // Os comandos chegaram com o menu `/` aberto ("Carregando…"): refaz a lista.
    Effect::new(move |_| {
        chat.commands.with(|_| ());
        if menu.with_untracked(|m| m.as_ref().is_some_and(|m| m.slash)) {
            update_menu();
        }
    });

    let accept = move |i: usize| {
        let Some(m) = menu.get_untracked() else { return };
        let Some(item) = m.items.get(i) else { return };
        let value = text.get_untracked();
        let (start, end) = (m.start.min(value.len()), m.end.min(value.len()));
        let next = format!("{}{}{}", &value[..start], item.insert, &value[end..]);
        let caret = start + item.insert.len();
        text.set(next.clone());
        menu.set(None);
        request_animation_frame(move || {
            if let Some(el) = ta.get_untracked() {
                el.set_value(&next);
                let c = byte_to_utf16(&next, caret);
                let _ = el.set_selection_range(c, c);
                let _ = el.focus();
            }
            autosize();
            // Pasta escolhida: já mostra o conteúdo dela.
            if next[..caret].ends_with('/') {
                update_menu();
            }
        });
    };

    let submit = move || {
        let t = text.get_untracked();
        let imgs = images.get_untracked();
        if t.trim().is_empty() && imgs.is_empty() {
            return;
        }
        text.set(String::new());
        images.set(vec![]);
        menu.set(None);
        request_animation_frame(autosize);
        chat.submit(t, imgs);
    };

    let on_keydown = move |e: web_sys::KeyboardEvent| {
        let key = e.key();
        if let Some(m) = menu.get_untracked() {
            match key.as_str() {
                "ArrowDown" | "ArrowUp" => {
                    e.prevent_default();
                    let n = m.items.len().max(1);
                    let sel = if key == "ArrowDown" { (m.sel + 1) % n } else { (m.sel + n - 1) % n };
                    menu.update(|mm| {
                        if let Some(mm) = mm {
                            mm.sel = sel;
                        }
                    });
                    return;
                }
                "Enter" | "Tab" if !m.items.is_empty() && !e.shift_key() => {
                    e.prevent_default();
                    accept(m.sel);
                    return;
                }
                "Escape" => {
                    e.prevent_default();
                    e.stop_propagation();
                    menu.set(None);
                    return;
                }
                _ => {}
            }
        }
        match key.as_str() {
            "Enter" if !e.shift_key() && !e.is_composing() => {
                e.prevent_default();
                submit();
            }
            "Escape" if chat.busy.get_untracked() => {
                e.prevent_default();
                chat.interrupt();
            }
            "Tab" if e.shift_key() => {
                e.prevent_default();
                let cycle = mode_cycle(chat.bypass_allowed.get_untracked());
                let cur = chat.mode.get_untracked();
                let i = cycle.iter().position(|m| *m == cur).map_or(0, |i| (i + 1) % cycle.len());
                chat.change_mode(cycle[i].to_string());
            }
            _ => {}
        }
    };

    // O Leptos tipa `paste` como `Event`; o objeto real é um `ClipboardEvent`.
    let on_paste = move |e: web_sys::Event| {
        let e: web_sys::ClipboardEvent = e.unchecked_into();
        let Some(dt) = e.clipboard_data() else { return };
        let items = dt.items();
        let mut got = false;
        for i in 0..items.length() {
            if let Some(it) = items.get(i) {
                if it.kind() == "file" && it.type_().starts_with("image/") {
                    if let Ok(Some(f)) = it.get_as_file() {
                        read_image(chat, images, f);
                        got = true;
                    }
                }
            }
        }
        if got {
            e.prevent_default();
        }
    };

    let on_drop = move |e: web_sys::DragEvent| {
        e.prevent_default();
        dragging.set(false);
        let Some(files) = e.data_transfer().and_then(|d| d.files()) else { return };
        for i in 0..files.length() {
            if let Some(f) = files.get(i) {
                read_image(chat, images, f);
            }
        }
    };

    let on_pick = move |_| {
        let Some(inp) = file_input.get_untracked() else { return };
        if let Some(files) = inp.files() {
            for i in 0..files.length() {
                if let Some(f) = files.get(i) {
                    read_image(chat, images, f);
                }
            }
        }
        inp.set_value("");
    };

    // Lista de esforço conforme o modelo escolhido.
    let efforts = move || {
        let m = chat.model.get();
        let levels = chat.models.with(|ms| ms.iter().find(|x| x.value == m).map(|x| x.effort_levels.clone()).unwrap_or_default());
        if levels.is_empty() {
            DEFAULT_EFFORTS.iter().map(|s| s.to_string()).collect::<Vec<_>>()
        } else {
            levels
        }
    };
    let model_options = move || {
        let cur = chat.model.get();
        let mut list: Vec<ModelView> = chat.models.get();
        if !cur.is_empty() && !list.iter().any(|m| m.value == cur) {
            list.push(ModelView { value: cur.clone(), display_name: cur.clone(), ..Default::default() });
        }
        list
    };

    let busy_label = move || {
        if !chat.busy.get() {
            return None;
        }
        let pending = chat.perms.with(|p| !p.is_empty());
        Some(if pending {
            "Aguardando sua resposta".to_string()
        } else if chat.status.get().as_deref() == Some("compacting") {
            "Compactando a conversa…".to_string()
        } else if let Some(name) = chat.running_tool() {
            format!("Rodando {name}…")
        } else if chat.live.with(|l| l.as_ref().is_some_and(|b| b.thinking)) || chat.thinking_tokens.get() > 0 && chat.live.with(|l| l.is_none()) {
            let t = chat.thinking_tokens.get();
            if t > 0 { format!("Pensando… (~{t} tokens)") } else { "Pensando…".to_string() }
        } else if chat.live.with(|l| l.is_some()) {
            "Escrevendo…".to_string()
        } else {
            "Pensando…".to_string()
        })
    };

    view! {
        <div
            class="composer-wrap"
            class:dragging=move || dragging.get()
            on:dragover=move |e: web_sys::DragEvent| {
                e.prevent_default();
                dragging.set(true);
            }
            on:dragleave=move |_| dragging.set(false)
            on:drop=on_drop
        >
            {move || {
                busy_label()
                    .map(|l| {
                        view! {
                            <div class="activity">
                                <span class="spinner"></span>
                                <span>{l}</span>
                                <span class="muted small">"Esc para interromper"</span>
                            </div>
                        }
                    })
            }}
            {move || {
                let q = chat.queue.get();
                (!q.is_empty())
                    .then(|| {
                        view! {
                            <div class="queue">
                                {q
                                    .into_iter()
                                    .map(|m| {
                                        let id = m.id;
                                        let label = if m.text.trim().is_empty() { format!("{} imagem(ns)", m.images.len()) } else { m.text.clone() };
                                        view! {
                                            <span class="queued" title="Será enviada quando o turno atual terminar">
                                                <span class="muted">"na fila:"</span>
                                                <span class="queued-text">{label}</span>
                                                <button class="tab-close" title="Tirar da fila" on:click=move |_| chat.queue.update(|q| q.retain(|x| x.id != id))>
                                                    "×"
                                                </button>
                                            </span>
                                        }
                                    })
                                    .collect_view()}
                            </div>
                        }
                    })
            }}
            <div class="composer-box">
                {move || {
                    menu.get()
                        .map(|m| {
                            let sel = m.sel;
                            view! {
                                <div class="menu" class:slash=m.slash>
                                    {m.items.is_empty().then(|| view! { <div class="menu-empty muted">"Carregando comandos…"</div> })}
                                    {m
                                        .items
                                        .into_iter()
                                        .enumerate()
                                        .map(|(i, it)| {
                                            view! {
                                                <div
                                                    class="menu-item"
                                                    class:sel=i == sel
                                                    on:mousedown=move |e: web_sys::MouseEvent| {
                                                        e.prevent_default();
                                                        accept(i);
                                                    }
                                                >
                                                    <span class="menu-label">{it.label}</span>
                                                    {(!it.hint.is_empty()).then(|| view! { <span class="menu-hint">{it.hint}</span> })}
                                                    {(!it.badge.is_empty()).then(|| view! { <span class="badge subtle">{it.badge}</span> })}
                                                    <span class="menu-detail">{it.detail}</span>
                                                </div>
                                            }
                                        })
                                        .collect_view()}
                                </div>
                            }
                        })
                }}
                {move || {
                    let imgs = images.get();
                    (!imgs.is_empty())
                        .then(|| {
                            view! {
                                <div class="thumbs">
                                    {imgs
                                        .into_iter()
                                        .enumerate()
                                        .map(|(i, im)| {
                                            view! {
                                                <span class="thumb" title=im.name.clone()>
                                                    <img src=im.url alt=im.name.clone() />
                                                    <button
                                                        class="thumb-x"
                                                        title="Remover"
                                                        on:click=move |_| {
                                                            images
                                                                .update(|v| {
                                                                    if i < v.len() {
                                                                        v.remove(i);
                                                                    }
                                                                })
                                                        }
                                                    >
                                                        "×"
                                                    </button>
                                                </span>
                                            }
                                        })
                                        .collect_view()}
                                </div>
                            }
                        })
                }}
                <textarea
                    node_ref=ta
                    rows="1"
                    placeholder=move || {
                        if chat.busy.get() {
                            "Escreva a próxima mensagem (vai para a fila)…"
                        } else {
                            "Mensagem para o Claude. / para comandos, @ para arquivos, cole imagens."
                        }
                    }
                    prop:value=move || text.get()
                    on:input=move |e| {
                        text.set(event_target_value(&e));
                        autosize();
                        update_menu();
                    }
                    on:click=move |_| update_menu()
                    on:keydown=on_keydown
                    on:paste=on_paste
                    on:blur=move |_| set_timeout(move || { let _ = menu.try_set(None); }, Duration::from_millis(150))
                ></textarea>
                <div class="composer-bar">
                    <select
                        class="sel"
                        title="Modo de permissão (Shift+Tab alterna)"
                        prop:value=move || chat.mode.get()
                        on:change=move |e| chat.change_mode(event_target_value(&e))
                    >
                        {move || {
                            let mut modes = mode_cycle(chat.bypass_allowed.get());
                            let cur = chat.mode.get();
                            if !modes.contains(&cur.as_str()) && !cur.is_empty() {
                                modes.push(match cur.as_str() {
                                    "dontAsk" => "dontAsk",
                                    "auto" => "auto",
                                    _ => "default",
                                });
                            }
                            modes
                                .into_iter()
                                .map(|m| view! { <option value=m selected=move || chat.mode.get() == m>{mode_label(m)}</option> })
                                .collect_view()
                        }}
                    </select>
                    <select
                        class="sel"
                        title="Modelo"
                        prop:value=move || chat.model.get()
                        on:focus=move |_| chat.load_caps()
                        on:mousedown=move |_| chat.load_caps()
                        on:change=move |e| chat.change_model(event_target_value(&e))
                    >
                        <option value="">"Modelo padrão"</option>
                        {move || {
                            model_options()
                                .into_iter()
                                .filter(|m| m.value != "default")
                                .map(|m| {
                                    let v = m.value.clone();
                                    let tip = format!("{} {}", m.description, m.resolved.clone().unwrap_or_default());
                                    view! {
                                        <option value=m.value.clone() title=tip selected=move || chat.model.get() == v>
                                            {m.display_name}
                                        </option>
                                    }
                                })
                                .collect_view()
                        }}
                    </select>
                    <select
                        class="sel"
                        title="Esforço de raciocínio"
                        prop:value=move || chat.effort.get()
                        on:change=move |e| chat.change_effort(event_target_value(&e))
                    >
                        <option value="">"Esforço: auto"</option>
                        {move || {
                            efforts()
                                .into_iter()
                                .map(|l| {
                                    let v = l.clone();
                                    view! { <option value=l.clone() selected=move || chat.effort.get() == v>{format!("Esforço: {l}")}</option> }
                                })
                                .collect_view()
                        }}
                    </select>
                    <input node_ref=file_input type="file" accept="image/png,image/jpeg,image/gif,image/webp" multiple class="hidden" on:change=on_pick />
                    <button class="btn ghost sm" title="Anexar imagem" on:click=move |_| { if let Some(i) = file_input.get_untracked() { i.click(); } }>
                        "Imagem"
                    </button>
                    <span class="grow"></span>
                    {move || {
                        chat.busy
                            .get()
                            .then(|| {
                                view! {
                                    <button class="btn danger sm" title="Interromper (Esc)" on:click=move |_| chat.interrupt()>
                                        "Parar"
                                    </button>
                                }
                            })
                    }}
                    <button
                        class="btn sm"
                        disabled=move || text.with(|t| t.trim().is_empty()) && images.with(|i| i.is_empty())
                        on:click=move |_| submit()
                    >
                        {move || if chat.busy.get() { "Pôr na fila" } else { "Enviar" }}
                    </button>
                </div>
            </div>
        </div>
    }
}

/// Foca a caixa de texto do composer desta aba (ao trocar de aba ou responder uma permissão).
pub fn focus_composer(root: &web_sys::Element) {
    if let Ok(Some(el)) = root.query_selector(".composer-box textarea") {
        if let Ok(el) = el.dyn_into::<web_sys::HtmlElement>() {
            let _ = el.focus();
        }
    }
}
