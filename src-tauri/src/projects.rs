//! Árvore da sidebar: contas -> projetos -> conversas.
//!
//! - Metadados de cada `.jsonl` vêm do cache `session_meta` (chave: caminho + tamanho + mtime);
//!   só arquivos novos ou alterados são relidos.
//! - Atribuição: a conversa só aparece na conta que a regra/override atribui ao seu `cwd`
//!   (`cfg.account_for(cwd).id == conta`). Cópias em outras contas são ignoradas, mas o projeto
//!   recebe o aviso `also_in` com as contas que também têm histórico daquela pasta.
//! - Título, fixar e arquivar ficam na tabela `session_ui` do SQLite do app.

use anyhow::Result;
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use tandem_core::config::{Account, Config};
use tandem_core::paths::norm;
use tandem_core::sessions::{self, SessionMeta};
use tandem_core::store::Store;

/// Preferências de UI de uma conversa (tabela `session_ui`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct SessionUi {
    pub title: Option<String>,
    pub pinned: bool,
    pub archived: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SessionItem {
    pub id: String,
    pub account: String,
    /// Caminho do `.jsonl` (argumento de `load_transcript`).
    pub path: String,
    /// Título exibido: renomeado no app > título do CLI > primeiro prompt.
    pub title: String,
    /// Título dado no app (`rename_session`), se houver.
    pub custom_title: Option<String>,
    pub first_prompt: Option<String>,
    /// ISO 8601 (UTC), como no `.jsonl`.
    pub started: Option<String>,
    pub updated: Option<String>,
    pub prompts: u32,
    pub assistant_messages: u32,
    pub size: u64,
    pub pinned: bool,
    pub archived: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ProjectNode {
    /// `cwd` real do projeto (ou `[pasta-codificada]` se a conversa não tiver `cwd`).
    pub path: String,
    /// Último trecho do caminho, para exibir.
    pub name: String,
    pub updated: Option<String>,
    /// Outras contas que também têm conversas desta pasta (histórico copiado/misturado).
    pub also_in: Vec<String>,
    /// Override manual desta pasta, se houver (id da conta).
    pub override_account: Option<String>,
    /// A pasta foi aberta à mão ("Abrir pasta") e está salva em `config.folders`.
    /// Pastas assim aparecem na sidebar mesmo sem nenhuma conversa ainda.
    pub manual: bool,
    /// Ordenadas: fixadas primeiro, depois mais recentes.
    pub sessions: Vec<SessionItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct AccountTree {
    pub account: String,
    pub name: String,
    pub color: String,
    pub is_default: bool,
    /// Ordenados pelo mais recente.
    pub projects: Vec<ProjectNode>,
}

/// Metadados de todas as conversas de uma conta, usando e alimentando o cache.
pub fn account_metas(store: &Store, acc: &Account) -> Result<Vec<SessionMeta>> {
    let mut out = vec![];
    for f in sessions::session_files(acc) {
        let Ok(md) = std::fs::metadata(&f) else { continue };
        let (key, size, mtime) = (f.to_string_lossy().to_string(), md.len() as i64, sessions::mtime_secs(&md));
        let cached = store.cached_meta(&key, size, mtime)?.and_then(|j| serde_json::from_str::<SessionMeta>(&j).ok());
        let m = match cached {
            Some(m) => m,
            None => match sessions::read_meta(&acc.id, &f) {
                Ok(m) => {
                    store.put_meta(&key, size, mtime, &serde_json::to_string(&m)?)?;
                    m
                }
                Err(_) => continue, // arquivo sumiu ou está sendo escrito; entra na próxima leitura
            },
        };
        if m.prompts > 0 || m.assistant_messages > 0 {
            out.push(m);
        }
    }
    Ok(out)
}

pub fn ui_for_account(store: &Store, account: &str) -> Result<HashMap<String, SessionUi>> {
    let mut st = store.conn.prepare("SELECT session, title, pinned, archived FROM session_ui WHERE account=?1")?;
    let rows = st.query_map(params![account], |r| {
        Ok((r.get::<_, String>(0)?, SessionUi { title: r.get(1)?, pinned: r.get::<_, i64>(2)? != 0, archived: r.get::<_, i64>(3)? != 0 }))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub fn get_ui(store: &Store, account: &str, session: &str) -> Result<SessionUi> {
    Ok(ui_for_account(store, account)?.remove(session).unwrap_or_default())
}

/// Grava as preferências de UI (upsert). Linhas sem nada são apagadas.
pub fn set_ui(store: &Store, account: &str, session: &str, ui: &SessionUi) -> Result<()> {
    if ui == &SessionUi::default() {
        store.conn.execute("DELETE FROM session_ui WHERE account=?1 AND session=?2", params![account, session])?;
    } else {
        store.conn.execute(
            "INSERT INTO session_ui(account, session, title, pinned, archived) VALUES (?1,?2,?3,?4,?5)
             ON CONFLICT(account, session) DO UPDATE SET title=excluded.title, pinned=excluded.pinned, archived=excluded.archived",
            params![account, session, ui.title, ui.pinned as i64, ui.archived as i64],
        )?;
    }
    Ok(())
}

fn last_segment(path: &str) -> String {
    path.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().filter(|s| !s.is_empty()).unwrap_or(path).to_string()
}

/// Monta a árvore. `only`: devolve só esta conta (a varredura cobre todas, para o aviso `also_in`).
pub fn build_tree(cfg: &Config, store: &Store, only: Option<&str>) -> Result<Vec<AccountTree>> {
    // Por conta: metas atribuídas a ela + pastas (norm) onde há cópias que não são dela.
    let mut owned: Vec<(&Account, Vec<SessionMeta>)> = vec![];
    let mut foreign: BTreeMap<String, BTreeSet<String>> = BTreeMap::new(); // pasta -> contas com cópia
    for acc in &cfg.accounts {
        let metas = account_metas(store, acc)?;
        let mut mine = vec![];
        for m in metas {
            match m.cwd.as_deref() {
                Some(c) if cfg.account_for(c).id != acc.id => {
                    foreign.entry(norm(c)).or_default().insert(acc.id.clone());
                }
                _ => mine.push(m),
            }
        }
        owned.push((acc, mine));
    }
    let mut out = vec![];
    for (acc, metas) in owned {
        if only.is_some_and(|o| o != acc.id) {
            continue;
        }
        let ui = ui_for_account(store, &acc.id)?;
        let mut projects = vec![];
        for (path, list) in sessions::group_by_project(metas) {
            let mut items: Vec<SessionItem> = list
                .into_iter()
                .map(|m| {
                    let u = ui.get(&m.id).cloned().unwrap_or_default();
                    SessionItem {
                        title: u.title.clone().unwrap_or_else(|| m.display_title()),
                        custom_title: u.title,
                        pinned: u.pinned,
                        archived: u.archived,
                        id: m.id,
                        account: m.account,
                        path: m.path.to_string_lossy().into_owned(),
                        first_prompt: m.first_prompt,
                        started: m.started,
                        updated: m.updated,
                        prompts: m.prompts,
                        assistant_messages: m.assistant_messages,
                        size: m.size,
                    }
                })
                .collect();
            items.sort_by(|a, b| b.pinned.cmp(&a.pinned).then_with(|| b.updated.cmp(&a.updated)));
            let key = norm(&path);
            let also_in = foreign.get(&key).map(|s| s.iter().filter(|a| **a != acc.id).cloned().collect()).unwrap_or_default();
            let override_account = cfg.overrides.iter().find(|(p, _)| norm(p) == key).map(|(_, a)| a.clone());
            projects.push(ProjectNode {
                name: last_segment(&path),
                updated: items.iter().filter_map(|s| s.updated.clone()).max(),
                manual: cfg.has_folder(&path),
                path,
                also_in,
                override_account,
                sessions: items,
            });
        }
        // Pastas abertas à mão ("Abrir pasta") entram mesmo sem conversa, para dar onde clicar.
        for folder in cfg.folders.iter().filter(|f| cfg.account_for(f).id == acc.id) {
            if projects.iter().any(|p| norm(&p.path) == norm(folder)) {
                continue;
            }
            projects.push(ProjectNode {
                path: folder.clone(),
                name: last_segment(folder),
                updated: None,
                also_in: vec![],
                override_account: cfg.overrides.iter().find(|(p, _)| norm(p) == norm(folder)).map(|(_, a)| a.clone()),
                manual: true,
                sessions: vec![],
            });
        }
        // Sem conversa ainda (`updated: None`) a pasta fica no fim da lista da conta.
        projects.sort_by(|a, b| b.updated.cmp(&a.updated));
        out.push(AccountTree {
            account: acc.id.clone(),
            name: acc.name.clone(),
            color: acc.color.clone(),
            is_default: acc.id == cfg.default_account,
            projects,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn write_session(dir: &std::path::Path, proj: &str, id: &str, cwd: &str, ts: &str) {
        let pd = dir.join("projects").join(proj);
        std::fs::create_dir_all(&pd).unwrap();
        let mut f = std::fs::File::create(pd.join(format!("{id}.jsonl"))).unwrap();
        let cwd_json = serde_json::to_string(cwd).unwrap();
        writeln!(f, r#"{{"type":"user","cwd":{cwd_json},"timestamp":"{ts}","message":{{"role":"user","content":"pergunta {id}"}}}}"#).unwrap();
    }

    #[test]
    fn tree_respects_attribution_and_ui() {
        let tmp = tempfile::tempdir().unwrap();
        let (pd, ad) = (tmp.path().join("pessoal"), tmp.path().join("trabalho"));
        let mut cfg = Config::default();
        cfg.accounts[0].config_dir = pd.to_string_lossy().into();
        cfg.add_account("trabalho", Some("Trabalho"), Some(&ad.to_string_lossy()), None).unwrap();
        cfg.add_rule(r"C:\Trabalho", "trabalho").unwrap();

        write_session(&pd, "c--Outro", "s1", r"C:\Outro", "2026-11-01T10:00:00Z");
        write_session(&pd, "c--Trabalho-Portal", "s2", r"C:\Trabalho\Portal", "2026-11-01T11:00:00Z"); // cópia antiga na pessoal
        write_session(&ad, "c--Trabalho-Portal", "s2", r"C:\Trabalho\Portal", "2026-11-01T11:00:00Z");
        write_session(&ad, "c--Trabalho-Portal", "s3", r"C:\Trabalho\Portal", "2026-11-02T11:00:00Z");

        let store = Store::memory().unwrap();
        set_ui(&store, "trabalho", "s2", &SessionUi { title: Some("Renomeada".into()), pinned: true, archived: false }).unwrap();
        let tree = build_tree(&cfg, &store, None).unwrap();
        assert_eq!(tree.len(), 2);
        let p = &tree[0];
        assert_eq!(p.account, "pessoal");
        assert_eq!(p.projects.len(), 1);
        assert_eq!(p.projects[0].name, "Outro");
        let a = &tree[1];
        assert_eq!(a.projects.len(), 1);
        let portal = &a.projects[0];
        assert_eq!(portal.name, "Portal");
        assert_eq!(portal.also_in, vec!["pessoal".to_string()]);
        // Fixada primeiro, mesmo sendo mais antiga.
        assert_eq!(portal.sessions[0].id, "s2");
        assert_eq!(portal.sessions[0].title, "Renomeada");
        assert_eq!(portal.sessions[1].title, "pergunta s3");

        // Segunda leitura vem do cache e dá o mesmo resultado; filtro por conta.
        let only = build_tree(&cfg, &store, Some("trabalho")).unwrap();
        assert_eq!(only, vec![a.clone()]);

        // Desfazer tudo apaga a linha.
        set_ui(&store, "trabalho", "s2", &SessionUi::default()).unwrap();
        assert!(ui_for_account(&store, "trabalho").unwrap().is_empty());
    }

    #[test]
    fn manual_folders_show_up_without_sessions() {
        let tmp = tempfile::tempdir().unwrap();
        let (pd, ad) = (tmp.path().join("pessoal"), tmp.path().join("trabalho"));
        let mut cfg = Config::default();
        cfg.accounts[0].config_dir = pd.to_string_lossy().into();
        cfg.add_account("trabalho", Some("Trabalho"), Some(&ad.to_string_lossy()), None).unwrap();
        cfg.add_rule(r"C:\Trabalho", "trabalho").unwrap();
        write_session(&pd, "c--Outro", "s1", r"C:\Outro", "2026-11-01T10:00:00Z");
        // Uma pasta nova (sem conversa) e uma que já tem conversa.
        cfg.add_folder(r"C:\Trabalho\Novo");
        cfg.add_folder(r"c:/outro");

        let store = Store::memory().unwrap();
        let tree = build_tree(&cfg, &store, None).unwrap();
        let pessoal = &tree[0];
        assert_eq!(pessoal.projects.len(), 1, "a pasta com conversa não é duplicada");
        assert!(pessoal.projects[0].manual, "pasta conhecida também é marcada como aberta à mão");
        // A regra manda a pasta nova para a conta trabalho, mesmo sem nenhuma conversa lá.
        let trabalho = &tree[1];
        assert_eq!(trabalho.projects.len(), 1);
        assert_eq!(trabalho.projects[0].name, "Novo");
        assert!(trabalho.projects[0].manual && trabalho.projects[0].sessions.is_empty());
        assert!(trabalho.projects[0].updated.is_none());
    }
}
