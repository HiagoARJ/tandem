//! Busca de arquivos do projeto para as @-menções do composer.
//!
//! A lista é montada com o crate `ignore` (respeita `.gitignore`, `.ignore` e o exclude global
//! do git, mesmo fora de um repositório) e fica em cache por alguns segundos, já que a UI
//! consulta a cada tecla. A busca é difusa: as letras da consulta precisam aparecer em ordem
//! no caminho; ganham pontos sequências contínuas, início de segmento e o nome do arquivo.

use serde::Serialize;
use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Máximo de entradas lidas por projeto (pastas gigantes não travam a busca).
const MAX_ENTRIES: usize = 60_000;
/// Validade do cache da lista de arquivos.
const CACHE_TTL: Duration = Duration::from_secs(20);

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct FileHit {
    /// Caminho relativo ao projeto, com `/`.
    pub path: String,
    pub is_dir: bool,
}

#[derive(Debug, Clone)]
struct Entry {
    path: String,
    lower: String,
    is_dir: bool,
}

type Cache = Mutex<HashMap<String, (Instant, Arc<Vec<Entry>>)>>;

fn cache() -> &'static Cache {
    static C: OnceLock<Cache> = OnceLock::new();
    C.get_or_init(Default::default)
}

/// Lê a árvore do projeto (sem `.git`), respeitando os arquivos de ignore.
fn walk(root: &Path) -> Vec<Entry> {
    let mut out = Vec::new();
    let walker = ignore::WalkBuilder::new(root)
        .hidden(false)
        .git_ignore(true)
        .git_global(true)
        .git_exclude(true)
        .require_git(false)
        .follow_links(false)
        .filter_entry(|e| e.file_name() != ".git")
        .build();
    for ent in walker.flatten() {
        if out.len() >= MAX_ENTRIES {
            break;
        }
        let Ok(rel) = ent.path().strip_prefix(root) else { continue };
        let path = rel.to_string_lossy().replace('\\', "/");
        if path.is_empty() {
            continue;
        }
        let is_dir = ent.file_type().is_some_and(|t| t.is_dir());
        out.push(Entry { lower: path.to_lowercase(), path, is_dir });
    }
    out
}

fn entries(root: &Path) -> Arc<Vec<Entry>> {
    let key = root.to_string_lossy().to_lowercase();
    if let Some((t, list)) = cache().lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        if t.elapsed() < CACHE_TTL {
            return list.clone();
        }
    }
    let list = Arc::new(walk(root));
    cache().lock().unwrap_or_else(|e| e.into_inner()).insert(key, (Instant::now(), list.clone()));
    list
}

/// Pontuação difusa de `q` (minúsculo) em `path` (minúsculo). `None` = não casa.
fn score(path: &str, q: &str) -> Option<i64> {
    if q.is_empty() {
        return Some(0);
    }
    let name_start = path.rfind('/').map_or(0, |i| i + 1);
    let name = &path[name_start..];
    let p: Vec<char> = path.chars().collect();
    let mut sc: i64 = 0;
    let mut pi = 0usize;
    let mut prev: Option<usize> = None;
    for qc in q.chars() {
        let mut found = None;
        while pi < p.len() {
            if p[pi] == qc {
                found = Some(pi);
                pi += 1;
                break;
            }
            pi += 1;
        }
        let i = found?;
        sc += 1;
        if prev.is_some_and(|pr| pr + 1 == i) {
            sc += 5;
        }
        if i == 0 || matches!(p[i - 1], '/' | '_' | '-' | '.' | ' ') {
            sc += 4;
        }
        prev = Some(i);
    }
    if name.contains(q) {
        sc += 30;
        if name.starts_with(q) {
            sc += 15;
        }
    } else if path.contains(q) {
        sc += 12;
    }
    // Caminhos curtos e rasos primeiro.
    sc -= (path.len() as i64) / 12 + path.matches('/').count() as i64 * 2;
    Some(sc)
}

/// Busca `query` no projeto `cwd`. Consulta vazia lista o nível de cima (pastas primeiro).
pub fn search(cwd: &Path, query: &str, limit: usize) -> Vec<FileHit> {
    let list = entries(cwd);
    let q = query.trim().trim_start_matches('@').replace('\\', "/").to_lowercase();
    let mut hits: Vec<(i64, &Entry)> = if q.is_empty() {
        list.iter().filter(|e| !e.path.contains('/')).map(|e| (if e.is_dir { 1 } else { 0 }, e)).collect()
    } else {
        list.iter().filter_map(|e| score(&e.lower, &q).map(|s| (s, e))).collect()
    };
    hits.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.path.len().cmp(&b.1.path.len())).then_with(|| a.1.path.cmp(&b.1.path)));
    hits.into_iter().take(limit).map(|(_, e)| FileHit { path: e.path.clone(), is_dir: e.is_dir }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn respects_gitignore_and_ranks_names() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("src/chat")).unwrap();
        std::fs::create_dir_all(d.path().join("target/debug")).unwrap();
        std::fs::write(d.path().join(".gitignore"), "target/\n").unwrap();
        std::fs::write(d.path().join("src/chat/composer.rs"), "").unwrap();
        std::fs::write(d.path().join("src/main.rs"), "").unwrap();
        std::fs::write(d.path().join("target/debug/composer.rs"), "").unwrap();
        let hits = search(d.path(), "compo", 10);
        assert_eq!(hits.first().map(|h| h.path.as_str()), Some("src/chat/composer.rs"));
        assert!(hits.iter().all(|h| !h.path.starts_with("target")), "{hits:?}");
        let top = search(d.path(), "", 10);
        assert!(top.iter().any(|h| h.path == "src" && h.is_dir), "{top:?}");
        assert!(score("src/main.rs", "xyz").is_none());
    }
}
