//! Janela sem moldura e **vidro real** (Mica/Acrylic), mais as preferências visuais da interface.
//!
//! O `tauri.conf.json` cria a janela com `decorations: false` e `transparent: true`: a moldura do
//! Windows (barra de título, botões, borda) não é desenhada, e o fundo da janela é transparente
//! para que o **DWM** possa pintar o material por trás da interface. Quem desenha a barra de
//! título, os botões e as alças de redimensionar é a interface (`ui/src/shell/`).
//!
//! Três coisas acontecem aqui:
//!
//! 1. **Material de fundo.** Preferimos o **Mica** (`DWMWA_SYSTEMBACKDROP_TYPE = DWMSBT_MAINWINDOW`),
//!    que é o material de janela principal do Windows 11 e praticamente não custa nada, porque é o
//!    próprio compositor que o desenha. Se o Mica não existir (Windows 10, ou 11 muito antigo),
//!    caímos no **Acrylic**. Se nenhum dos dois der, devolvemos `"none"` e a interface pinta um
//!    fundo **sólido** do tema — o app continua inteiro, só sem o vidro.
//! 2. **Cantos arredondados.** Numa janela sem moldura o DWM não arredonda nada por padrão, então
//!    pedimos `DWMWA_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND`. Sem isso os cantos saem quadrados.
//! 3. **Modo escuro da moldura.** `DWMWA_USE_IMMERSIVE_DARK_MODE` ajusta a sombra e a borda de 1px
//!    que o DWM ainda desenha em volta da janela; sem ele um tema escuro ganha um contorno claro.
//!
//! O efeito é **reaplicado** quando o tema troca de claro para escuro (ou vice-versa), porque o
//! Mica tem duas variantes e a borda do DWM também. Quem dispara isso é a interface, pelo comando
//! [`set_ui_prefs`] (ou [`refresh_window_glass`], quando só o claro/escuro do sistema mudou).
//!
//! Arrastar, maximizar e redimensionar **não** passam por aqui: a interface usa a API de janela do
//! próprio Tauri (`startDragging`, `toggleMaximize`, `startResizeDragging`, ...), liberada em
//! `capabilities/default.json`. Isso é de propósito — assim o encaixe nas laterais e o `Win+seta`
//! continuam sendo os do Windows.
//!
//! **Várias janelas.** Arrastar uma aba para fora abre outra janela só com ela
//! ([`window_open_tab`]). Todas recebem o mesmo vidro, e [`closed`] é o único lugar que reage ao
//! fechamento de uma janela: encerra as conversas e os terminais DELA e, se era a última, as
//! execuções de scripts (que são do app inteiro).

use crate::error::{fail, CmdResult};
use crate::state;
use serde::Serialize;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use tandem_core::config::UiPrefs;
use tauri::{AppHandle, Manager, Runtime, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

/// Material aplicado na janela, como a interface o enxerga (atributo `data-backdrop` no `<html>`).
pub mod backdrop {
    /// Mica (Windows 11): material da janela principal, desenhado pelo compositor.
    pub const MICA: &str = "mica";
    /// Acrylic: alternativa com desfoque, usada quando o Mica não existe.
    pub const ACRYLIC: &str = "acrylic";
    /// Sem vidro: a interface pinta um fundo sólido do tema.
    pub const NONE: &str = "none";
}

/// Estado do material aplicado, guardado para a interface poder perguntar depois
/// (`get_ui_prefs`) sem reaplicar nada.
pub struct Backdrop(pub Mutex<String>);

/// O que a interface recebe para montar o primeiro quadro: tema, nível de efeitos, material que
/// deu certo e o claro/escuro do sistema (o tema `tahoe` segue esse último).
#[derive(Debug, Clone, Serialize)]
pub struct UiPrefsView {
    pub theme: String,
    pub effects: String,
    /// `mica` | `acrylic` | `none`.
    pub backdrop: String,
    /// O Windows está no modo escuro?
    pub system_dark: bool,
    /// A janela está maximizada? (A barra de título muda o ícone e o raio dos cantos.)
    pub maximized: bool,
}

// ---------------------------------------------------------------------------------------------
// Windows: DWM + window-vibrancy
// ---------------------------------------------------------------------------------------------

#[cfg(windows)]
mod win {
    use std::ffi::c_void;
    use windows_sys::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    };

    /// `HWND` da janela. Vem pelo `raw-window-handle` (e não pelo `window.hwnd()` do Tauri) para
    /// não depender da versão do crate `windows` que o Tauri usa por dentro.
    pub fn hwnd(window: &impl raw_window_handle::HasWindowHandle) -> Option<*mut c_void> {
        match window.window_handle().ok()?.as_raw() {
            raw_window_handle::RawWindowHandle::Win32(h) => Some(h.hwnd.get() as *mut c_void),
            _ => None,
        }
    }

    /// Grava um atributo do DWM. Devolve `false` quando a versão do Windows não conhece o atributo
    /// (é o caso esperado em máquinas antigas: ignoramos e seguimos).
    fn set_attr<T>(hwnd: *mut c_void, attr: u32, value: &T) -> bool {
        // SAFETY: `hwnd` veio do handle da janela viva, e passamos o tamanho exato de `T`.
        let hr = unsafe { DwmSetWindowAttribute(hwnd, attr, value as *const T as *const c_void, std::mem::size_of::<T>() as u32) };
        hr == 0
    }

    /// Cantos arredondados do Windows 11. Numa janela sem moldura é isso que evita canto quadrado.
    pub fn round_corners(hwnd: *mut c_void) -> bool {
        set_attr(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE as u32, &DWMWCP_ROUND)
    }

    /// Modo escuro imersivo: ajusta a sombra e a borda de 1px que o DWM desenha.
    pub fn immersive_dark(hwnd: *mut c_void, dark: bool) -> bool {
        set_attr(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE as u32, &(u32::from(dark)))
    }

    /// Cor da borda de 1px (0x00BBGGRR). É o detalhe que faz a janela "acender" na cor do tema.
    pub fn border_color(hwnd: *mut c_void, bgr: u32) -> bool {
        set_attr(hwnd, DWMWA_BORDER_COLOR as u32, &bgr)
    }
}

/// Fundo opaco do tema, para quando não há vidro (nível "off" ou Windows sem suporte).
/// São as mesmas cores de `--app-bg` no `ui/src/styles.css`; mudar lá pede mudar aqui.
#[cfg(windows)]
fn solid(dark: bool) -> tauri::window::Color {
    if dark {
        tauri::window::Color(11, 10, 16, 255)
    } else {
        tauri::window::Color(243, 243, 247, 255)
    }
}

/// Aplica (ou remove) o material de fundo e devolve o nome do que ficou valendo.
///
/// `enabled = false` (nível de efeitos "off") limpa o material: a janela fica opaca e a interface
/// desenha fundos sólidos, que é o modo para máquina fraca.
#[cfg(windows)]
pub fn apply_glass(window: &WebviewWindow<impl Runtime>, dark: bool, enabled: bool) -> String {
    let hwnd = win::hwnd(window);
    // Cantos e modo escuro valem sempre, com ou sem vidro.
    if let Some(h) = hwnd {
        win::round_corners(h);
        win::immersive_dark(h, dark);
        // Borda sutil na cor do vidro, não na cor do acento: um contorno colorido forte fica
        // chamativo e some quando a janela perde o foco, o que parecia defeito.
        win::border_color(h, if dark { 0x0024_1C18 } else { 0x00E6_E2DC });
    }

    if !enabled {
        let _ = window_vibrancy::clear_mica(window);
        let _ = window_vibrancy::clear_acrylic(window);
        // Sem material, a janela transparente mostraria o desktop: voltamos a janela a opaca.
        let _ = window.set_background_color(Some(solid(dark)));
        return backdrop::NONE.into();
    }

    // Janela transparente de novo (o modo "off" pode ter deixado uma cor sólida).
    let _ = window.set_background_color(Some(tauri::window::Color(0, 0, 0, 0)));
    if window_vibrancy::apply_mica(window, Some(dark)).is_ok() {
        return backdrop::MICA.into();
    }
    // Acrylic: no Windows 11 moderno é `DWMSBT_TRANSIENTWINDOW`; no 10 v1809+ é a API antiga,
    // que precisa de uma cor de tintura (senão o desfoque sai cinza).
    // `window_vibrancy::Color` é um ALIAS de `(u8, u8, u8, u8)`, não um tipo tupla: passa-se a
    // tupla direto. O alfa 190 é a tintura do Acrylic antigo (Windows 10 v1809+); sem cor o
    // desfoque sai cinza.
    let tint: window_vibrancy::Color = if dark { (18, 16, 24, 190) } else { (248, 247, 252, 190) };
    if window_vibrancy::apply_acrylic(window, Some(tint)).is_ok() {
        return backdrop::ACRYLIC.into();
    }
    // Nem Mica nem Acrylic: fundo sólido, sem quebrar nada.
    let _ = window.set_background_color(Some(solid(dark)));
    backdrop::NONE.into()
}

/// Fora do Windows não há Mica nem Acrylic: a interface usa fundo sólido.
#[cfg(not(windows))]
pub fn apply_glass(_window: &WebviewWindow<impl Runtime>, _dark: bool, _enabled: bool) -> String {
    backdrop::NONE.into()
}

/// O Windows está no modo escuro? Vem do tema da janela (que acompanha o do sistema).
fn system_dark<R: Runtime>(window: &WebviewWindow<R>) -> bool {
    matches!(window.theme(), Ok(tauri::Theme::Dark))
}

/// Aplica o vidro numa janela, de acordo com as preferências.
fn reapply_one<R: Runtime>(w: &WebviewWindow<R>, prefs: &UiPrefs) -> String {
    // Fixa o tema DA JANELA, e não só os atributos do DWM. Com a janela em "seguir o sistema",
    // o `tao` reaplica o claro/escuro do Windows a cada `WM_SETTINGCHANGE` — aviso que o Windows
    // dispara por qualquer mudança de configuração, várias vezes por dia. Num Windows claro, isso
    // devolvia o vidro claro por baixo de uma interface escura, até o usuário escolher o tema de
    // novo. Só o `tahoe` segue o sistema; os outros ficam fixos no claro ou no escuro.
    let fixo = if prefs.theme == "tahoe" {
        None
    } else if tandem_core::config::LIGHT_THEMES.contains(&prefs.theme.as_str()) {
        Some(tauri::Theme::Light)
    } else {
        Some(tauri::Theme::Dark)
    };
    let _ = w.set_theme(fixo);
    apply_glass(w, prefs.is_dark(system_dark(w)), prefs.wants_backdrop())
}

/// Aplica o vidro em todas as janelas e guarda o resultado no estado.
fn reapply<R: Runtime>(app: &AppHandle<R>, prefs: &UiPrefs) -> String {
    let mut name: String = backdrop::NONE.into();
    for w in app.webview_windows().values() {
        name = reapply_one(w, prefs);
    }
    if let Some(st) = app.try_state::<Backdrop>() {
        *state::lock(&st.0) = name.clone();
    }
    name
}

/// Monta a resposta dos comandos para a janela `w` (a que perguntou).
fn view<R: Runtime>(w: &WebviewWindow<R>, prefs: UiPrefs, backdrop: String) -> UiPrefsView {
    UiPrefsView { theme: prefs.theme, effects: prefs.effects, backdrop, system_dark: system_dark(w), maximized: w.is_maximized().unwrap_or(false) }
}

// ---------------------------------------------------------------------------------------------
// Várias janelas
// ---------------------------------------------------------------------------------------------

/// Número da próxima janela extra (`tandem-1`, `tandem-2`...). O prefixo está nas permissões
/// (`capabilities/default.json`).
static NEXT_WINDOW: AtomicU64 = AtomicU64::new(1);

/// Uma janela fechou: encerra o que era dela. Os processos de conversa levam até 2 s para sair
/// por bem; se ainda há outras janelas, isso corre por trás para não travá-las.
pub fn closed<R: Runtime>(app: &AppHandle<R>, label: &str) {
    let ultima = !app.webview_windows().keys().any(|l| l != label);
    super::terminal::shutdown_window(app, label);
    if ultima {
        super::chat::shutdown_window(app, label);
        super::runner::shutdown_all(app);
    } else {
        let (app, label) = (app.clone(), label.to_string());
        std::thread::spawn(move || super::chat::shutdown_window(&app, &label));
    }
}

/// Liga o [`closed`] ao fechamento da janela.
fn track<R: Runtime>(w: &WebviewWindow<R>) {
    let (app, label) = (w.app_handle().clone(), w.label().to_string());
    w.on_window_event(move |e| {
        if matches!(e, tauri::WindowEvent::Destroyed) {
            closed(&app, &label);
        }
    });
}

/// Abre uma janela nova com a aba `tab` (o `TabKind` da interface), na posição da tela onde a
/// aba foi solta. A aba chega à interface por um script que roda antes dela
/// (`window.__TANDEM_JANELA__`), lido pelo `stores/app.ts`.
///
/// `async` de propósito: criar janela num comando síncrono trava no Windows (o comando roda na
/// thread da interface, que é a mesma que a janela nova precisa para nascer).
#[tauri::command(rename_all = "snake_case")]
pub async fn window_open_tab<R: Runtime>(app: AppHandle<R>, tab: serde_json::Value, x: f64, y: f64, width: f64, height: f64) -> CmdResult<String> {
    let label = format!("tandem-{}", NEXT_WINDOW.fetch_add(1, Ordering::SeqCst));
    let init = format!("window.__TANDEM_JANELA__ = {};", serde_json::json!({ "tab": tab }));
    let w = WebviewWindowBuilder::new(&app, &label, WebviewUrl::App("index.html".into()))
        .title("Tandem")
        .inner_size(width.max(820.0), height.max(520.0))
        .min_inner_size(820.0, 520.0)
        .position(x, y)
        .decorations(false)
        .transparent(true)
        .shadow(true)
        .disable_drag_drop_handler()
        .initialization_script(&init)
        .build()
        .map_err(|e| fail(format!("não consegui abrir a janela nova: {e}")))?;
    track(&w);
    reapply_one(&w, &state::config(&app).ui);
    let _ = w.set_focus();
    Ok(label)
}

// ---------------------------------------------------------------------------------------------
// Comandos
// ---------------------------------------------------------------------------------------------

/// Preferências visuais atuais + o material que deu certo na janela.
///
/// A interface chama isso no arranque. Ela já pintou o primeiro quadro com o que estava no
/// `localStorage`; esta resposta é a fonte da verdade e corrige a tela se divergir.
#[tauri::command(rename_all = "snake_case")]
pub fn get_ui_prefs<R: Runtime>(app: AppHandle<R>, window: WebviewWindow<R>) -> CmdResult<UiPrefsView> {
    let prefs = state::config(&app).ui;
    let current = app.try_state::<Backdrop>().map(|s| state::lock(&s.0).clone()).unwrap_or_else(|| backdrop::NONE.into());
    Ok(view(&window, prefs, current))
}

/// Grava tema e/ou nível de efeitos no `config.toml` e reaplica o vidro da janela.
///
/// Campos `None` não mudam (dá para trocar só o nível de efeitos). Não emitimos `config-changed`
/// de propósito: esse evento faz a interface recarregar contas e conversas, e trocar de tema não
/// mexe em nada disso.
#[tauri::command(rename_all = "snake_case")]
pub fn set_ui_prefs<R: Runtime>(
    app: AppHandle<R>,
    window: WebviewWindow<R>,
    theme: Option<String>,
    effects: Option<String>,
) -> CmdResult<UiPrefsView> {
    let prefs = {
        let st = app.state::<Mutex<tandem_core::config::Config>>();
        let mut guard = state::lock(&st);
        let mut next = guard.clone();
        if let Some(t) = theme.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            next.ui.theme = t.to_string();
        }
        if let Some(e) = effects.as_deref().map(str::trim).filter(|e| matches!(*e, "full" | "subtle" | "off")) {
            next.ui.effects = e.to_string();
        }
        // Gravar pode falhar (disco cheio, pasta somente leitura). A preferência ainda vale nesta
        // sessão: trocar de tema não pode virar um erro que impede de usar o app.
        if let Err(e) = next.save() {
            eprintln!("aviso: não deu para salvar as preferências visuais: {e:#}");
        }
        *guard = next.clone();
        next.ui
    };
    let name = reapply(&app, &prefs);
    Ok(view(&window, prefs, name))
}

/// Reaplica o vidro sem mexer nas preferências.
///
/// Serve para o tema `tahoe`, que segue o claro/escuro do Windows: quando o sistema muda, a
/// interface detecta pelo `prefers-color-scheme` e chama isso para o Mica trocar de variante.
#[tauri::command(rename_all = "snake_case")]
pub fn refresh_window_glass<R: Runtime>(app: AppHandle<R>, window: WebviewWindow<R>) -> CmdResult<UiPrefsView> {
    let prefs = state::config(&app).ui;
    let name = reapply(&app, &prefs);
    Ok(view(&window, prefs, name))
}

/// Aplica o vidro no arranque, antes de a interface carregar.
///
/// Fazemos aqui (e não no JS) para a janela já abrir com o material e a cor certos: aplicar depois
/// faria um quadro branco piscar.
pub fn setup<R: Runtime>(app: &mut tauri::App<R>) -> anyhow::Result<()> {
    app.manage(Backdrop(Mutex::new(backdrop::NONE.into())));
    let handle = app.handle().clone();
    let prefs = state::config(&handle).ui;
    reapply(&handle, &prefs);
    if let Some(w) = app.get_webview_window("main") {
        track(&w);
    }
    Ok(())
}

command_group!(get_ui_prefs, set_ui_prefs, refresh_window_glass, window_open_tab);
