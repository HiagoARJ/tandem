//! Comandos Tauri, um módulo por área. Cada módulo declara os seus comandos com
//! [`command_group!`] **no próprio arquivo**; aqui só juntamos os grupos.
//!
//! Para adicionar um comando num módulo existente (ex.: `chat.rs`):
//! 1. escreva a função com `#[tauri::command(rename_all = "snake_case")]`;
//! 2. acrescente o nome dela no `command_group!(...)` no fim do mesmo arquivo.
//!
//! Nada mais precisa mudar (nem aqui, nem no `main.rs`).

use tauri::ipc::Invoke;
use tauri::{App, Runtime};

/// Declara os comandos de um módulo. Gera `NAMES` (nomes visíveis ao JS) e `handler()`
/// (o `generate_handler!` só deste grupo).
macro_rules! command_group {
    ($($cmd:ident),* $(,)?) => {
        /// Nomes dos comandos deste módulo, como chamados pelo `invoke` do JS.
        pub const NAMES: &[&str] = &[$(stringify!($cmd)),*];

        /// Handler do Tauri que atende só os comandos deste módulo.
        pub fn handler<R: tauri::Runtime>() -> impl Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static {
            tauri::generate_handler![$($cmd),*]
        }
    };
}

pub mod accounts;
pub mod chat;
pub mod context;
pub mod envfiles;
pub mod git;
pub mod guard;
pub mod metrics;
pub mod runner;
pub mod sessions;
pub mod setup;
pub mod terminal;
pub mod viewer;
pub mod window;

type BoxedHandler<R> = Box<dyn Fn(Invoke<R>) -> bool + Send + Sync + 'static>;

/// Handler único para o `invoke_handler` do Tauri: despacha para o grupo dono do comando.
pub fn handlers<R: Runtime>() -> impl Fn(Invoke<R>) -> bool + Send + Sync + 'static {
    let groups: Vec<(&'static [&'static str], BoxedHandler<R>)> = vec![
        (accounts::NAMES, Box::new(accounts::handler::<R>())),
        (sessions::NAMES, Box::new(sessions::handler::<R>())),
        (chat::NAMES, Box::new(chat::handler::<R>())),
        (context::NAMES, Box::new(context::handler::<R>())),
        (metrics::NAMES, Box::new(metrics::handler::<R>())),
        (setup::NAMES, Box::new(setup::handler::<R>())),
        (git::NAMES, Box::new(git::handler::<R>())),
        (envfiles::NAMES, Box::new(envfiles::handler::<R>())),
        (guard::NAMES, Box::new(guard::handler::<R>())),
        (runner::NAMES, Box::new(runner::handler::<R>())),
        (terminal::NAMES, Box::new(terminal::handler::<R>())),
        (viewer::NAMES, Box::new(viewer::handler::<R>())),
        (window::NAMES, Box::new(window::handler::<R>())),
    ];
    if cfg!(debug_assertions) {
        // Nome repetido entre módulos faria um comando "sumir" sem erro.
        let mut seen = std::collections::HashSet::new();
        for (names, _) in &groups {
            for n in names.iter() {
                assert!(seen.insert(*n), "comando Tauri duplicado: {n}");
            }
        }
    }
    move |invoke: Invoke<R>| {
        let cmd = invoke.message.command().to_string();
        match groups.iter().find(|(names, _)| names.contains(&cmd.as_str())) {
            Some((_, h)) => h(invoke),
            None => false,
        }
    }
}

/// Inicialização de cada módulo (estado extra, threads, watchers). Chamado no `setup` do app.
pub fn setup<R: Runtime>(app: &mut App<R>) -> anyhow::Result<()> {
    accounts::setup(app)?;
    sessions::setup(app)?;
    chat::setup(app)?;
    metrics::setup(app)?;
    setup::setup(app)?;
    git::setup(app)?;
    envfiles::setup(app)?;
    // Depois de `metrics` e `chat`: a thread do limite de consumo lê um e para o outro.
    guard::setup(app)?;
    runner::setup(app)?;
    terminal::setup(app)?;
    // Por último: o vidro da janela depende da config já carregada.
    window::setup(app)?;
    Ok(())
}
