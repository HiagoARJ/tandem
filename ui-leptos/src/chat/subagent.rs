//! Aba **somente leitura** com a transcrição de um sub-agente (ferramenta `Task`).
//!
//! O CLI grava cada sub-agente em `projects/<proj>/<sessionId>/subagents/agent-<id>.jsonl`,
//! com um `.meta.json` ao lado (tipo do agente, descrição e o `toolUseId` da chamada `Task`).
//! Como ali **todas** as linhas são `isSidechain`, o backend detecta a pasta `subagents` e
//! inclui essas linhas na transcrição (ver `src-tauri/src/commands/sessions.rs`).
//!
//! Não há composer nem processo: o sub-agente já terminou (ou está rodando dentro da conversa
//! principal, que é quem fala com o CLI).

use crate::api;
use crate::app::AppCtx;
use crate::chat::transcript::TranscriptList;
use crate::chat::types::Entry;
use leptos::prelude::*;
use leptos::task::spawn_local;

#[component]
pub fn SubagentView(path: String, label: String) -> impl IntoView {
    let ctx = AppCtx::get();
    let entries = RwSignal::new(Vec::<Entry>::new());
    let loading = RwSignal::new(true);
    let error = RwSignal::new(None::<String>);
    // `StoredValue` deixa o fecho `Copy`, para poder ir para vários handlers.
    let file = StoredValue::new(path.clone());

    let load = move || {
        let p = file.get_value();
        loading.set(true);
        spawn_local(async move {
            match api::load_transcript(&p).await {
                Ok(t) => {
                    let items = t.items.into_iter().enumerate().map(|(i, item)| Entry { key: format!("sa{i}"), item }).collect();
                    let _ = entries.try_set(items);
                    let _ = error.try_set(None);
                }
                Err(e) => {
                    let _ = error.try_set(Some(e));
                }
            }
            let _ = loading.try_set(false);
        });
    };
    load();

    // Enquanto o sub-agente roda o arquivo cresce: recarrega quando o watcher avisar.
    Effect::new(move |prev: Option<u64>| {
        let tick = ctx.sessions_tick.get();
        let p = file.get_value();
        if prev.is_some_and(|x| x != tick) && ctx.last_change.with_untracked(|c| c.paths.iter().any(|q| q.eq_ignore_ascii_case(&p))) {
            load();
        }
        tick
    });

    let reveal = move |_| {
        // Abre a pasta que contém o `.jsonl` do sub-agente.
        let dir = file.get_value().rsplit_once(['\\', '/']).map(|(d, _)| d.to_string()).unwrap_or_default();
        spawn_local(async move {
            if let Err(e) = api::reveal_path(&dir).await {
                ctx.error(e);
            }
        });
    };

    view! {
        <div class="chat subagent-tab">
            <div class="subagent-head">
                <span class="tool-icon">"◈"</span>
                <strong>{label}</strong>
                <span class="badge subtle">"somente leitura"</span>
                <span class="grow"></span>
                <code class="muted small" title=path.clone()>{path.clone()}</code>
                <button class="btn ghost xs" title="Abrir a pasta no Explorer" on:click=reveal>"pasta"</button>
                <button class="btn ghost xs" title="Recarregar" on:click=move |_| load()>"⟳"</button>
            </div>
            <div class="chat-body">
                <Show when=move || loading.get() && entries.with(Vec::is_empty)>
                    <div class="muted small pad">"Lendo a transcrição do sub-agente…"</div>
                </Show>
                {move || error.get().map(|e| view! { <div class="sys error">{format!("Não deu para ler: {e}")}</div> })}
                <TranscriptList entries=entries busy=Signal::derive(move || false) />
            </div>
        </div>
    }
}
