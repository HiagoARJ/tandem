//! "Abrir pasta": escolhe uma pasta no seletor nativo do Windows e começa uma conversa nela,
//! mesmo que a pasta ainda não tenha histórico nenhum.
//!
//! Fluxo: `pick_folder` (diálogo nativo, no backend) -> este cartão mostra qual conta as regras
//! indicam e deixa trocar -> `open_folder` salva a pasta em `config.folders` (e o override, se a
//! conta escolhida for outra) -> a pasta passa a aparecer na sidebar e volta na próxima abertura.

use crate::api;
use crate::app::AppCtx;
use crate::types::*;
use crate::util::Dot;
use leptos::prelude::*;
use leptos::task::spawn_local;

/// Explica em português de onde veio a conta sugerida.
fn reason_text(reason: &str) -> String {
    match reason.split_once(':') {
        Some(("rule", prefix)) => format!("regra da pasta {prefix}"),
        _ if reason == "override" => "override manual desta pasta".into(),
        _ => "conta padrão (nenhuma regra casou)".into(),
    }
}

/// Botão que abre o seletor nativo. `picked` recebe a pasta escolhida.
#[component]
pub fn PickFolderButton(picked: RwSignal<Option<PickedFolder>>, #[prop(optional)] label: Option<&'static str>) -> impl IntoView {
    let ctx = AppCtx::get();
    let busy = RwSignal::new(false);
    let click = move |_| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        spawn_local(async move {
            match api::pick_folder(None).await {
                // `None` = o usuário fechou o diálogo: não é erro.
                Ok(Some(f)) => picked.set(Some(f)),
                Ok(None) => {}
                Err(e) => ctx.error(format!("Abrir pasta: {e}")),
            }
            let _ = busy.try_set(false);
        });
    };
    view! {
        <button class="btn ghost sm" title="Escolher uma pasta e começar uma conversa nela" disabled=move || busy.get() on:click=click>
            {move || if busy.get() { "Escolhendo…".to_string() } else { label.unwrap_or("+ Abrir pasta").to_string() }}
        </button>
    }
}

/// Cartão de confirmação: mostra a conta sugerida, deixa trocar e abre a conversa.
#[component]
pub fn OpenFolderDialog(picked: RwSignal<Option<PickedFolder>>) -> impl IntoView {
    let ctx = AppCtx::get();
    let account = RwSignal::new(String::new());
    let busy = RwSignal::new(false);

    // Toda vez que uma pasta nova é escolhida, o seletor volta para a conta sugerida.
    Effect::new(move |_| {
        if let Some(f) = picked.get() {
            account.set(f.account);
        }
    });

    let close = move || {
        picked.set(None);
        busy.set(false);
    };

    // `start`: além de salvar a pasta, abre uma aba de conversa nova nela.
    let confirm = move |start: bool| {
        let Some(f) = picked.get_untracked() else { return };
        let acc = account.get_untracked();
        busy.set(true);
        spawn_local(async move {
            match api::open_folder(&f.path, Some(&acc)).await {
                Ok(saved) => {
                    ctx.reload_tree();
                    ctx.reload_accounts();
                    if start {
                        ctx.open(TabKind::Chat(ChatTarget { account: saved.account.clone(), project: saved.path.clone(), session: None }));
                    } else {
                        ctx.info(format!("Pasta '{}' adicionada à conta {}.", saved.name, saved.account));
                    }
                    picked.set(None);
                }
                Err(e) => ctx.error(format!("Abrir pasta: {e}")),
            }
            let _ = busy.try_set(false);
        });
    };

    view! {
        {move || {
            picked
                .get()
                .map(|f| {
                    let changed = {
                        let sugerida = f.account.clone();
                        move || account.get() != sugerida
                    };
                    view! {
                        <div class="modal-backdrop" on:click=move |_| close()>
                            <div class="modal" on:click=|e| e.stop_propagation()>
                                <h3>"Abrir pasta"</h3>
                                <p class="muted small">
                                    "A conversa roda nesta pasta (é o diretório de trabalho do Claude). "
                                    "A pasta fica salva e volta na próxima abertura do app."
                                </p>
                                <dl class="kv">
                                    <dt>"Pasta"</dt>
                                    <dd><code>{f.path.clone()}</code></dd>
                                    <dt>"Conta"</dt>
                                    <dd>
                                        <div class="row">
                                            {move || view! { <Dot color=ctx.color_of(&account.get()) /> }}
                                            <select prop:value=move || account.get() on:change=move |e| account.set(event_target_value(&e))>
                                                {move || {
                                                    ctx.accounts
                                                        .get()
                                                        .into_iter()
                                                        .map(|a| {
                                                            let id = a.id.clone();
                                                            view! { <option value=a.id.clone() selected=move || account.get() == id>{a.name.clone()}</option> }
                                                        })
                                                        .collect_view()
                                                }}
                                            </select>
                                        </div>
                                        <div class="muted small">{format!("Sugerida por: {}", reason_text(&f.reason))}</div>
                                        <Show when=changed.clone()>
                                            <div class="muted small">"Trocar aqui grava um override manual só para esta pasta."</div>
                                        </Show>
                                    </dd>
                                </dl>
                                {f
                                    .known
                                    .then(|| view! { <div class="sys notice">"Esta pasta (ou uma subpasta dela) já tem histórico. Nada é perdido: ela só é fixada na lista."</div> })}
                                <div class="row actions">
                                    <button class="btn" disabled=move || busy.get() on:click=move |_| confirm(true)>
                                        {move || if busy.get() { "Abrindo…" } else { "Abrir conversa" }}
                                    </button>
                                    <button class="btn ghost" disabled=move || busy.get() on:click=move |_| confirm(false)>
                                        "Só adicionar à lista"
                                    </button>
                                    <button class="btn ghost" on:click=move |_| close()>"Cancelar"</button>
                                </div>
                            </div>
                        </div>
                    }
                })
        }}
    }
}
