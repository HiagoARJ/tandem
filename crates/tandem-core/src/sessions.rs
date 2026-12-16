//! Conversas gravadas pelo CLI em `<configDir>/projects/<cwd-codificado>/<sessionId>.jsonl`.
//! O app só lê: quem escreve é o CLI, então tudo continua compatível com `claude --resume`.

use crate::config::Account;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SessionMeta {
    pub account: String,
    pub id: String,
    pub path: PathBuf,
    /// Nome da pasta em `projects/`.
    pub project_dir: String,
    pub cwd: Option<String>,
    pub title: Option<String>,
    pub first_prompt: Option<String>,
    pub started: Option<String>,
    pub updated: Option<String>,
    pub prompts: u32,
    pub assistant_messages: u32,
    pub size: u64,
    pub mtime: i64,
}

impl SessionMeta {
    pub fn display_title(&self) -> String {
        self.title.clone().or_else(|| self.first_prompt.as_ref().map(|p| truncate(p, 80))).unwrap_or_else(|| "(sem título)".into())
    }
}

pub fn truncate(s: &str, n: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() <= n {
        s
    } else {
        format!("{}…", s.chars().take(n).collect::<String>())
    }
}

/// Extrai o valor de `"key":"..."` sem parsear a linha inteira (linhas podem ter MBs).
pub fn quick_str<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let pat = format!("\"{key}\":\"");
    let start = line.find(&pat)? + pat.len();
    let rest = &line[start..];
    let mut esc = false;
    for (i, c) in rest.char_indices() {
        match c {
            '\\' if !esc => esc = true,
            '"' if !esc => return Some(&rest[..i]),
            _ => esc = false,
        }
    }
    None
}

fn string_end(b: &[u8], mut i: usize) -> Option<usize> {
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            b'"' => return Some(i),
            _ => i += 1,
        }
    }
    None
}

/// Valores string de chaves do **nível superior** do objeto JSON da linha, sem alocar
/// nem parsear o resto. Para assim que acha todas as chaves pedidas.
pub fn top_fields<'a, const N: usize>(line: &'a str, keys: [&str; N]) -> [Option<&'a str>; N] {
    let mut out = [None; N];
    let mut found = 0;
    let b = line.as_bytes();
    let (mut i, mut depth, mut expect_key) = (0usize, 0i32, false);
    while i < b.len() {
        match b[i] {
            b'{' | b'[' => {
                depth += 1;
                expect_key = depth == 1 && b[i] == b'{';
                i += 1;
            }
            b'}' | b']' => {
                depth -= 1;
                i += 1;
            }
            b',' => {
                expect_key = depth == 1;
                i += 1;
            }
            b'"' => {
                let Some(end) = string_end(b, i + 1) else {
                    break;
                };
                if depth == 1 && expect_key {
                    expect_key = false;
                    let k = &line[i + 1..end];
                    i = end + 1;
                    while i < b.len() && matches!(b[i], b' ' | b':') {
                        i += 1;
                    }
                    if let Some(slot) = keys.iter().position(|x| *x == k) {
                        if i < b.len() && b[i] == b'"' {
                            let Some(e) = string_end(b, i + 1) else { break };
                            if out[slot].is_none() {
                                out[slot] = Some(&line[i + 1..e]);
                                found += 1;
                                if found == N {
                                    break;
                                }
                            }
                            i = e + 1;
                        }
                    }
                    continue;
                }
                i = end + 1;
            }
            _ => i += 1,
        }
    }
    out
}

pub fn line_type(line: &str) -> Option<&str> {
    top_fields(line, ["type"])[0]
}

/// Desfaz os escapes simples de um valor extraído cru (`\\` e `\"`).
pub fn unescape(s: &str) -> String {
    if s.contains('\\') {
        serde_json::from_str::<String>(&format!("\"{s}\"")).unwrap_or_else(|_| s.to_string())
    } else {
        s.to_string()
    }
}

/// Texto digitado pelo usuário (ignora tool_result, meta e comandos internos).
pub fn user_prompt_text(v: &Value) -> Option<String> {
    if v.get("isMeta").and_then(Value::as_bool) == Some(true) || v.get("isSidechain").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let content = v.get("message")?.get("content")?;
    let text = match content {
        Value::String(s) => s.clone(),
        Value::Array(blocks) => {
            if blocks.iter().any(|b| b.get("type").and_then(Value::as_str) == Some("tool_result")) {
                return None;
            }
            blocks
                .iter()
                .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
                .filter_map(|b| b.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("\n")
        }
        _ => return None,
    };
    let t = text.trim();
    if t.is_empty() || t.starts_with("<command-") || t.starts_with("<local-command") || t.starts_with("<system-reminder>") {
        return None;
    }
    Some(t.to_string())
}

/// Lê os metadados de uma conversa.
pub fn read_meta(account: &str, path: &Path) -> Result<SessionMeta> {
    let md = std::fs::metadata(path)?;
    let mut m = SessionMeta {
        account: account.into(),
        id: path.file_stem().unwrap_or_default().to_string_lossy().into(),
        path: path.to_path_buf(),
        project_dir: path.parent().and_then(Path::file_name).unwrap_or_default().to_string_lossy().into(),
        cwd: None,
        title: None,
        first_prompt: None,
        started: None,
        updated: None,
        prompts: 0,
        assistant_messages: 0,
        size: md.len(),
        mtime: mtime_secs(&md),
    };
    let mut custom_title = None;
    let mut ai_title = None;
    let mut last_request = String::new();
    let reader = BufReader::with_capacity(1 << 16, std::fs::File::open(path)?);
    for line in reader.lines() {
        let Ok(line) = line else { continue };
        let [ty, cwd, ts, req] = top_fields(&line, ["type", "cwd", "timestamp", "requestId"]);
        let Some(ty) = ty else { continue };
        match ty {
            "ai-title" => ai_title = serde_json::from_str::<Value>(&line).ok().and_then(|v| v["aiTitle"].as_str().map(String::from)),
            "custom-title" => custom_title = serde_json::from_str::<Value>(&line).ok().and_then(|v| v["customTitle"].as_str().map(String::from)),
            "summary" if ai_title.is_none() => {
                ai_title = serde_json::from_str::<Value>(&line).ok().and_then(|v| v["summary"].as_str().map(String::from))
            }
            "user" | "assistant" => {
                if m.cwd.is_none() {
                    m.cwd = cwd.map(unescape);
                }
                if let Some(ts) = ts {
                    if m.started.is_none() {
                        m.started = Some(ts.into());
                    }
                    m.updated = Some(ts.into());
                }
                if ty == "assistant" {
                    // Uma resposta vira várias linhas (uma por bloco): conta por requestId.
                    let id = req.unwrap_or_default();
                    if id.is_empty() || id != last_request {
                        m.assistant_messages += 1;
                        last_request = id.to_string();
                    }
                } else if !line.contains("\"tool_result\"") {
                    if let Some(t) = serde_json::from_str::<Value>(&line).ok().as_ref().and_then(user_prompt_text) {
                        m.prompts += 1;
                        if m.first_prompt.is_none() {
                            m.first_prompt = Some(truncate(&t, 300));
                        }
                    }
                }
            }
            _ => {}
        }
    }
    m.title = custom_title.or(ai_title);
    Ok(m)
}

pub fn mtime_secs(md: &std::fs::Metadata) -> i64 {
    md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64)
}

/// Todos os `.jsonl` de conversa (nível de `projects/<dir>/`, sem subagentes) de uma conta.
pub fn session_files(acc: &Account) -> Vec<PathBuf> {
    let mut out = vec![];
    let Ok(dirs) = std::fs::read_dir(acc.projects_dir()) else {
        return out;
    };
    for d in dirs.flatten().filter(|d| d.path().is_dir()) {
        let Ok(files) = std::fs::read_dir(d.path()) else {
            continue;
        };
        for f in files.flatten() {
            let p = f.path();
            if p.extension().is_some_and(|e| e == "jsonl") && p.is_file() {
                out.push(p);
            }
        }
    }
    out
}

/// Projeto = `cwd` real das conversas. Agrupa as conversas de uma conta por projeto.
/// A mesma sessão pode existir em duas pastas de `projects/` (ex.: aberta por um workspace
/// do VS Code): fica a cópia mais recente/maior. Projetos `C:\` e `c:\` são o mesmo.
pub fn group_by_project(sessions: Vec<SessionMeta>) -> BTreeMap<String, Vec<SessionMeta>> {
    let mut by_id: std::collections::HashMap<String, SessionMeta> = std::collections::HashMap::new();
    for s in sessions {
        match by_id.get(&s.id) {
            Some(prev) if (&prev.updated, prev.size) >= (&s.updated, s.size) => {}
            _ => {
                by_id.insert(s.id.clone(), s);
            }
        }
    }
    let mut names: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let mut map: BTreeMap<String, Vec<SessionMeta>> = BTreeMap::new();
    for s in by_id.into_values() {
        let raw = s.cwd.clone().unwrap_or_else(|| format!("[{}]", s.project_dir));
        let key = names.entry(crate::paths::norm(&raw)).or_insert(raw).clone();
        map.entry(key).or_default().push(s);
    }
    for v in map.values_mut() {
        v.sort_by(|a, b| b.updated.cmp(&a.updated));
    }
    map
}

/// Quantas linhas não vazias o arquivo tem (0 se não der para ler). Não parseia nada:
/// serve só para mostrar o tamanho de uma transcrição (ex.: a de um sub-agente).
pub fn count_lines(path: &Path) -> u32 {
    let Ok(f) = std::fs::File::open(path) else { return 0 };
    BufReader::new(f).lines().map_while(Result::ok).filter(|l| !l.trim().is_empty()).count() as u32
}

/// Linhas da conversa relevantes para exibir no chat (user, assistant, system).
pub fn load_transcript(path: &Path) -> Result<Vec<Value>> {
    let reader = BufReader::new(std::fs::File::open(path)?);
    let mut out = vec![];
    for line in reader.lines() {
        let line = line?;
        if matches!(line_type(&line), Some("user" | "assistant" | "system")) {
            if let Ok(v) = serde_json::from_str::<Value>(&line) {
                out.push(v);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn quick_str_handles_escapes() {
        let l = r#"{"type":"user","cwd":"C:\\Users\\X","msg":"a \"b\" c"}"#;
        assert_eq!(quick_str(l, "type"), Some("user"));
        assert_eq!(quick_str(l, "cwd"), Some(r"C:\\Users\\X"));
        assert_eq!(quick_str(l, "msg"), Some(r#"a \"b\" c"#));
    }

    #[test]
    fn top_fields_ignores_nested() {
        let l = r#"{"parentUuid":null,"message":{"type":"message","cwd":"X","arr":[{"type":"text"}]},"type":"assistant","cwd":"C:\\a \"q\""}"#;
        let [t, c] = top_fields(l, ["type", "cwd"]);
        assert_eq!(t, Some("assistant"));
        assert_eq!(unescape(c.unwrap()), r#"C:\a "q""#);
    }

    #[test]
    fn meta_from_transcript() {
        let dir = tempfile::tempdir().unwrap();
        let pd = dir.path().join("c--proj");
        std::fs::create_dir_all(&pd).unwrap();
        let p = pd.join("abc.jsonl");
        let mut f = std::fs::File::create(&p).unwrap();
        let lines = [
            r#"{"type":"user","cwd":"C:\\proj","timestamp":"2026-11-01T10:00:00Z","message":{"role":"user","content":"Corrigir o bug do login"}}"#,
            r#"{"parentUuid":"u1","message":{"id":"m1","type":"message","content":[{"type":"text","text":"ok"}]},"requestId":"r1","type":"assistant","cwd":"C:\\proj","timestamp":"2026-11-01T10:00:05Z"}"#,
            r#"{"parentUuid":"u1","message":{"id":"m1","type":"message","content":[{"type":"tool_use","id":"t1","name":"Read"}]},"requestId":"r1","type":"assistant","cwd":"C:\\proj","timestamp":"2026-11-01T10:00:06Z"}"#,
            r#"{"type":"user","cwd":"C:\\proj","timestamp":"2026-11-01T10:00:07Z","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1"}]}}"#,
            r#"{"type":"ai-title","aiTitle":"Bug do login","sessionId":"abc"}"#,
        ];
        for l in lines {
            writeln!(f, "{l}").unwrap();
        }
        drop(f);
        let m = read_meta("pessoal", &p).unwrap();
        assert_eq!(m.cwd.as_deref(), Some(r"C:\proj"));
        assert_eq!(m.title.as_deref(), Some("Bug do login"));
        assert_eq!(m.first_prompt.as_deref(), Some("Corrigir o bug do login"));
        assert_eq!((m.prompts, m.assistant_messages), (1, 1));
        assert_eq!(m.updated.as_deref(), Some("2026-11-01T10:00:07Z"));
    }
}
