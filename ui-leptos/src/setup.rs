//! Faixa de **primeira execução**: aparece no topo da área principal quando falta algo para
//! o app funcionar. Dois casos, em ordem de gravidade:
//!
//! 1. **`claude.exe` não encontrado** (`get_config` devolve `claude_exe_error`). Sem o CLI
//!    oficial nenhuma conversa roda, então a faixa fica em destaque e traz o seletor de arquivo
//!    nativo (`tauri-plugin-dialog`), um campo para colar o caminho e o botão de tentar a
//!    detecção automática de novo. O caminho escolhido é validado no backend
//!    (`check_claude_path` roda `claude --version`) antes de ir para o `config.toml`.
//! 2. **Nenhuma conta conectada** (nenhuma tem credencial): faixa discreta com atalho para a
//!    tela "Contas", onde fica o botão "Conectar conta".
//!
//! Quando os dois estão resolvidos o componente não renderiza nada.

use crate::api;
use crate::app::AppCtx;
use crate::types::TabKind;
use leptos::prelude::*;
use leptos::task::spawn_local;
use serde::Deserialize;
use serde_json::json;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    /// `window.__TAURI__.dialog.open(options)` (plugin `tauri-plugin-dialog`, exposto no global
    /// porque o app usa `withGlobalTauri: true`). Com `multiple:false` devolve `string | null`.
    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "dialog"], js_name = open, catch)]
    async fn tauri_dialog_open(options: JsValue) -> Result<JsValue, JsValue>;
}

/// Resposta de `check_claude_path` / `set_claude_path` (ver `src-tauri/src/commands/setup.rs`).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct ClaudeCheck {
    pub path: String,
    pub version: String,
    /// O caminho veio da detecção automática (PATH / `~/.local/bin`), sem precisar gravar nada.
    pub auto: bool,
}

/// Abre o seletor nativo de arquivo filtrando executáveis. `Ok(None)` = o usuário cancelou.
async fn pick_executable() -> Result<Option<String>, String> {
    if !api::is_tauri() {
        return Err("fora do app Tauri: seletor de arquivo indisponível".into());
    }
    let options = json!({
        "multiple": false,
        "directory": false,
        "title": "Selecione o executável do Claude Code",
        "filters": [{ "name": "Executável", "extensions": ["exe", "cmd", "bat"] }],
    });
    let ser = serde_wasm_bindgen::Serializer::json_compatible();
    let options = serde::Serialize::serialize(&options, &ser).map_err(|e| e.to_string())?;
    let out = tauri_dialog_open(options).await.map_err(|e| {
        e.as_string().unwrap_or_else(|| "não consegui abrir o seletor de arquivo".into())
    })?;
    Ok(out.as_string().filter(|s| !s.is_empty()))
}

/// Valida e grava o caminho. `None` = voltar à detecção automática.
async fn save_claude_path(path: Option<String>) -> Result<ClaudeCheck, String> {
    api::invoke("set_claude_path", json!({ "path": path })).await
}

#[component]
pub fn SetupBanner() -> impl IntoView {
    let ctx = AppCtx::get();
    // Caminho digitado/colado à mão (alternativa ao seletor, útil para caminhos de rede).
    let manual = RwSignal::new(String::new());
    // Evita dois cliques simultâneos (cada tentativa roda `claude --version`).
    let busy = RwSignal::new(false);
    // "Depois eu configuro": esconde só a faixa de contas, que não impede navegar no histórico.
    let hide_accounts = RwSignal::new(false);

    // O backend só manda `claude_exe` quando achou o executável; senão vem `claude_exe_error`.
    let missing_exe = Memo::new(move |_| ctx.config.with(|c| c.as_ref().is_some_and(|c| c.claude_exe.is_none())));
    let exe_error = move || ctx.config.with(|c| c.as_ref().and_then(|c| c.claude_exe_error.clone())).unwrap_or_default();
    // Nenhuma conta com credencial: o login é por conta, na tela "Contas".
    let no_creds = Memo::new(move |_| ctx.accounts.with(|a| !a.is_empty() && a.iter().all(|x| !x.has_credentials)));

    // Tenta gravar um caminho (ou `None` = detecção automática) e avisa o resultado.
    let apply = move |path: Option<String>| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        spawn_local(async move {
            match save_claude_path(path).await {
                Ok(c) => {
                    manual.set(String::new());
                    let onde = if c.auto { " (encontrado automaticamente)" } else { "" };
                    ctx.info(format!("Claude Code {} em {}{onde}.", c.version, c.path));
                    // `config-changed` já recarrega tudo, mas pedimos para não depender do evento.
                    ctx.reload_accounts();
                    ctx.reload_tree();
                }
                Err(e) => ctx.error(format!("Caminho recusado: {e}")),
            }
            busy.set(false);
        });
    };

    let browse = move |_| {
        if busy.get_untracked() {
            return;
        }
        spawn_local(async move {
            match pick_executable().await {
                Ok(Some(p)) => apply(Some(p)),
                Ok(None) => {}
                Err(e) => ctx.error(e),
            }
        });
    };

    view! {
        <Show when=move || missing_exe.get()>
            <div class="setup-banner danger">
                <div class="setup-icon">"⚠"</div>
                <div class="setup-body">
                    <strong>"O Claude Code (claude.exe) não foi encontrado"</strong>
                    <div class="muted small">
                        "O Relay não embute o agente: ele inicia o CLI oficial. Escolha o executável para continuar."
                    </div>
                    <div class="small err setup-detail">{exe_error}</div>
                    <div class="row setup-actions">
                        <button class="btn sm" disabled=move || busy.get() on:click=browse>
                            "Procurar claude.exe…"
                        </button>
                        <input
                            class="grow"
                            placeholder=r"ou cole o caminho, ex.: C:\Users\voce\.local\bin\claude.exe"
                            prop:value=move || manual.get()
                            on:input=move |e| manual.set(event_target_value(&e))
                            on:keydown=move |e| {
                                if e.key() == "Enter" {
                                    apply(Some(manual.get_untracked()))
                                }
                            }
                        />
                        <button
                            class="btn sm ghost"
                            disabled=move || busy.get() || manual.with(|m| m.trim().is_empty())
                            on:click=move |_| apply(Some(manual.get_untracked()))
                        >
                            "Usar"
                        </button>
                        <button
                            class="btn sm ghost"
                            title="Procurar de novo no PATH e em ~/.local/bin"
                            disabled=move || busy.get()
                            on:click=move |_| apply(None)
                        >
                            "Detectar de novo"
                        </button>
                    </div>
                </div>
            </div>
        </Show>

        <Show when=move || !missing_exe.get() && no_creds.get() && !hide_accounts.get()>
            <div class="setup-banner">
                <div class="setup-icon">"◐"</div>
                <div class="setup-body">
                    <strong>"Nenhuma conta conectada"</strong>
                    <div class="muted small">
                        "Faça o login de pelo menos uma conta para começar uma conversa. O histórico já existente continua visível."
                    </div>
                </div>
                <div class="row">
                    <button
                        class="btn sm"
                        on:click=move |_| {
                            ctx.open(TabKind::Accounts);
                        }
                    >
                        "Abrir Contas"
                    </button>
                    <button class="btn sm ghost" on:click=move |_| hide_accounts.set(true)>
                        "Depois"
                    </button>
                </div>
            </div>
        </Show>
    }
}
