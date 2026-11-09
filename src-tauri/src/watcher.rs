//! Observa `<conta>/projects` de cada conta (recursivo) e emite `sessions-changed` para a UI
//! atualizar a sidebar, por exemplo quando uma conversa é criada ou continua pelo terminal.
//!
//! Os eventos são agrupados (debounce de ~700 ms, no máximo a cada 2 s durante escrita
//! contínua) e o payload diz quais contas e arquivos mudaram:
//! `{ "accounts": ["pessoal"], "paths": ["C:\...\<sessão>.jsonl"] }` (`paths` limitado a 200;
//! lista vazia = "pode ter mudado qualquer coisa", ex.: renomear/fixar no app).
//! Se a pasta `projects` ainda não existe, observamos a pasta da conta e, quando ela
//! aparecer, refazemos os watchers.

use crate::state::{self, events, lock};
use notify::{EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde::Serialize;
use std::collections::BTreeSet;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, Runtime};

#[derive(Debug, Clone, Serialize)]
pub struct SessionsChanged {
    pub accounts: Vec<String>,
    /// `.jsonl` alterados (vazio = não informado).
    pub paths: Vec<String>,
}

/// Máximo de caminhos enviados num evento.
const MAX_PATHS: usize = 200;

/// Mensagem do watcher para a thread de debounce: (conta, a pasta `projects` ainda faltava, `.jsonl` alterados).
type Msg = (String, bool, Vec<String>);

/// Estado gerenciado: watchers ativos e o canal da thread de debounce.
pub struct Watchers {
    active: Mutex<Vec<RecommendedWatcher>>,
    tx: Mutex<Sender<Msg>>,
}

/// Inicia a thread de debounce e os watchers. Chamado uma vez no `setup`.
pub fn start<R: Runtime>(app: &AppHandle<R>) {
    let (tx, rx) = mpsc::channel::<Msg>();
    app.manage(Watchers { active: Mutex::new(vec![]), tx: Mutex::new(tx) });
    let handle = app.clone();
    std::thread::Builder::new()
        .name("duo-watcher".into())
        .spawn(move || {
            while let Ok(first) = rx.recv() {
                let mut changed = BTreeSet::from([first.0]);
                let mut need_rewatch = first.1;
                let mut paths: BTreeSet<String> = first.2.into_iter().collect();
                let started = Instant::now();
                loop {
                    let left = Duration::from_secs(2).saturating_sub(started.elapsed());
                    match rx.recv_timeout(Duration::from_millis(700).min(left)) {
                        Ok((acc, missing, p)) => {
                            changed.insert(acc);
                            need_rewatch |= missing;
                            if paths.len() < MAX_PATHS {
                                paths.extend(p);
                            }
                        }
                        Err(RecvTimeoutError::Timeout) => break,
                        Err(RecvTimeoutError::Disconnected) => return,
                    }
                    if left.is_zero() {
                        break;
                    }
                }
                if need_rewatch {
                    rewatch(&handle);
                }
                let payload = SessionsChanged {
                    accounts: changed.into_iter().collect(),
                    paths: paths.into_iter().take(MAX_PATHS).collect(),
                };
                let _ = handle.emit(events::SESSIONS_CHANGED, payload);
            }
        })
        .expect("thread do watcher");
    rewatch(app);
}

/// Refaz os watchers conforme as contas atuais (chamado quando a configuração muda).
pub fn rewatch<R: Runtime>(app: &AppHandle<R>) {
    let Some(w) = app.try_state::<Watchers>() else { return };
    let cfg = state::config(app);
    let tx = lock(&w.tx).clone();
    let mut list = vec![];
    for acc in &cfg.accounts {
        let projects = acc.projects_dir();
        let (dir, mode, missing) = if projects.is_dir() {
            (projects, RecursiveMode::Recursive, false)
        } else if acc.dir().is_dir() {
            (acc.dir(), RecursiveMode::NonRecursive, true)
        } else {
            continue;
        };
        let (id, tx) = (acc.id.clone(), tx.clone());
        let watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            let Ok(ev) = res else { return };
            if matches!(ev.kind, EventKind::Access(_)) {
                return;
            }
            let relevant = if missing {
                ev.paths.iter().any(|p| p.file_name().is_some_and(|n| n == "projects"))
            } else {
                ev.paths.iter().any(|p| p.extension().map_or(true, |e| e == "jsonl"))
            };
            if relevant {
                let jsonl = ev
                    .paths
                    .iter()
                    .filter(|p| p.extension().is_some_and(|e| e == "jsonl"))
                    .map(|p| p.to_string_lossy().into_owned())
                    .collect();
                let _ = tx.send((id.clone(), missing, jsonl));
            }
        });
        match watcher {
            Ok(mut wt) => match wt.watch(&dir, mode) {
                Ok(()) => list.push(wt),
                Err(e) => eprintln!("watcher: não deu para observar {}: {e}", dir.display()),
            },
            Err(e) => eprintln!("watcher: {e}"),
        }
    }
    *lock(&w.active) = list;
}
