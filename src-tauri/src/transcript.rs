//! Transforma as linhas do `.jsonl` de uma conversa em itens prontos para exibir:
//! mensagens do usuário e do assistente (markdown já em HTML), thinking, chamadas de
//! ferramenta (com o resultado acoplado) e avisos do sistema.
//!
//! Formato real do CLI: cada linha `assistant` traz **um** bloco de conteúdo (text, thinking
//! ou tool_use); os `tool_result` chegam em linhas `user` e são ligados pelo `tool_use_id`.

use crate::render::{code_block, escape, markdown, plain};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

/// Limite de caracteres de entrada/saída de ferramenta mostrados (o resto é cortado).
const MAX_TOOL_CHARS: usize = 12_000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ToolResult {
    pub html: String,
    pub is_error: bool,
    /// O texto foi cortado em [`MAX_TOOL_CHARS`].
    pub truncated: bool,
}

/// Um item da transcrição. Em JSON: `{"kind": "user" | "assistant" | "thinking" | "tool" | "system", ...}`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Item {
    User {
        uuid: String,
        ts: Option<String>,
        html: String,
        images: u32,
    },
    Assistant {
        uuid: String,
        ts: Option<String>,
        model: Option<String>,
        html: String,
    },
    Thinking {
        uuid: String,
        ts: Option<String>,
        html: String,
    },
    Tool {
        id: String,
        ts: Option<String>,
        name: String,
        summary: String,
        input_html: String,
        result: Option<ToolResult>,
    },
    /// `level`: command | info | notice | warning | error | compact.
    System {
        ts: Option<String>,
        level: String,
        html: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Transcript {
    pub session_id: Option<String>,
    pub cwd: Option<String>,
    pub items: Vec<Item>,
}

fn s<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k).and_then(Value::as_str)
}

fn cut(text: &str, max: usize) -> (String, bool) {
    if text.chars().count() <= max {
        (text.to_string(), false)
    } else {
        (format!("{}\n…", text.chars().take(max).collect::<String>()), true)
    }
}

/// Conteúdo entre `<tag>` e `</tag>`.
fn tag<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let open = format!("<{name}>");
    let close = format!("</{name}>");
    let a = text.find(&open)? + open.len();
    let b = text[a..].find(&close)? + a;
    Some(text[a..b].trim())
}

/// Resumo de uma linha para o cabeçalho do card da ferramenta.
pub fn tool_summary(name: &str, input: &Value) -> String {
    let pick = |keys: &[&str]| keys.iter().find_map(|k| s(input, k)).map(String::from);
    let first_line = |t: String| t.lines().next().unwrap_or("").chars().take(160).collect::<String>();
    let out = match name {
        "Bash" | "PowerShell" => pick(&["description"]).or_else(|| pick(&["command"])),
        "Read" | "Edit" | "Write" | "MultiEdit" | "NotebookEdit" => pick(&["file_path", "notebook_path"]),
        "Grep" | "Glob" => pick(&["pattern"]).map(|p| match s(input, "path") {
            Some(path) => format!("{p}  em {path}"),
            None => p,
        }),
        "WebFetch" => pick(&["url"]),
        "WebSearch" => pick(&["query"]),
        "Task" | "Agent" => pick(&["description", "prompt"]),
        "TodoWrite" => input.get("todos").and_then(Value::as_array).map(|t| format!("{} tarefa(s)", t.len())),
        "Skill" => pick(&["skill", "command"]),
        _ => None,
    };
    out.or_else(|| input.as_object()?.values().find_map(Value::as_str).map(String::from)).map(first_line).unwrap_or_default()
}

fn ext_of(path: Option<&str>) -> Option<&str> {
    path?.rsplit_once('.').map(|(_, e)| e).filter(|e| !e.contains(['/', '\\']))
}

/// HTML da entrada de uma ferramenta (comando, trechos editados ou o JSON).
pub fn tool_input_html(name: &str, input: &Value) -> String {
    let code = |text: &str, lang: Option<&str>| code_block(&cut(text, MAX_TOOL_CHARS).0, lang);
    match name {
        "Bash" => s(input, "command").map(|c| code(c, Some("bash"))),
        "PowerShell" => s(input, "command").map(|c| code(c, Some("ps1"))),
        "Write" => s(input, "content").map(|c| code(c, ext_of(s(input, "file_path")))),
        "Edit" => match (s(input, "old_string"), s(input, "new_string")) {
            (Some(o), Some(n)) => {
                let lang = ext_of(s(input, "file_path"));
                Some(format!(
                    "<div class=\"edit-old\"><div class=\"edit-label\">antes</div>{}</div><div class=\"edit-new\"><div class=\"edit-label\">depois</div>{}</div>",
                    code(o, lang),
                    code(n, lang)
                ))
            }
            _ => None,
        },
        _ => None,
    }
    .unwrap_or_else(|| code(&serde_json::to_string_pretty(input).unwrap_or_default(), Some("json")))
}

/// Texto de um `tool_result` (string ou lista de blocos text/image).
fn tool_result_text(content: Option<&Value>) -> String {
    match content {
        Some(Value::String(t)) => t.clone(),
        Some(Value::Array(blocks)) => blocks
            .iter()
            .map(|b| match s(b, "type") {
                Some("text") => s(b, "text").unwrap_or("").to_string(),
                Some("image") => "[imagem]".to_string(),
                Some(other) => format!("[{other}]"),
                None => String::new(),
            })
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

fn system_item(ts: Option<String>, level: &str, text: &str) -> Item {
    Item::System { ts, level: level.into(), html: escape(text) }
}

/// Converte uma mensagem de texto do usuário, tratando comandos e saídas locais do CLI.
fn user_text_item(uuid: &str, ts: Option<String>, text: &str, images: u32) -> Option<Item> {
    let t = text.trim();
    if t.is_empty() && images == 0 {
        return None;
    }
    if t.starts_with("<system-reminder>") {
        return None;
    }
    if let Some(name) = tag(t, "command-name") {
        let args = tag(t, "command-args").unwrap_or("");
        return Some(system_item(ts, "command", format!("{name} {args}").trim()));
    }
    if let Some(out) = tag(t, "local-command-stdout").or_else(|| tag(t, "local-command-stderr")) {
        if out.is_empty() {
            return None;
        }
        return Some(Item::System { ts, level: "info".into(), html: plain(&cut(out, MAX_TOOL_CHARS).0) });
    }
    if let Some(cmd) = tag(t, "bash-input") {
        return Some(system_item(ts, "command", &format!("! {cmd}")));
    }
    if let Some(out) = tag(t, "bash-stdout") {
        return (!out.is_empty()).then(|| Item::System { ts, level: "info".into(), html: plain(&cut(out, MAX_TOOL_CHARS).0) });
    }
    if t.starts_with("[Request interrupted") {
        return Some(system_item(ts, "notice", "Interrompido pelo usuário"));
    }
    Some(Item::User { uuid: uuid.into(), ts, html: markdown(t), images })
}

/// Monta a transcrição a partir das linhas já parseadas (`relay_core::sessions::load_transcript`).
/// As linhas de sub-agente (`isSidechain`) ficam de fora: elas têm transcrição própria.
pub fn build(lines: &[Value]) -> Transcript {
    build_with(lines, false)
}

/// Como [`build`], mas `sidechain = true` **inclui** as linhas `isSidechain`. É o que a aba
/// de leitura de um sub-agente usa, já que ali todas as linhas são sidechain.
pub fn build_with(lines: &[Value], sidechain: bool) -> Transcript {
    let mut items: Vec<Item> = vec![];
    // tool_use_id -> índice do item Tool, para acoplar o resultado.
    let mut tools: HashMap<String, usize> = HashMap::new();
    let mut session_id = None;
    let mut cwd = None;
    for v in lines {
        if !sidechain && v.get("isSidechain").and_then(Value::as_bool) == Some(true) {
            continue;
        }
        if session_id.is_none() {
            session_id = s(v, "sessionId").map(String::from);
        }
        if cwd.is_none() {
            cwd = s(v, "cwd").map(String::from);
        }
        let ts = s(v, "timestamp").map(String::from);
        let uuid = s(v, "uuid").unwrap_or("").to_string();
        match s(v, "type") {
            Some("system") => {
                let level = s(v, "level").unwrap_or("info");
                let text = s(v, "content").map(String::from).or_else(|| match s(v, "subtype") {
                    Some("api_error") => Some("Erro da API (o CLI tentou de novo)".into()),
                    _ => None,
                });
                if let Some(text) = text {
                    let level = if s(v, "subtype") == Some("compact_boundary") { "compact" } else { level };
                    items.push(system_item(ts, level, &text));
                }
            }
            Some("user") => {
                if v.get("isMeta").and_then(Value::as_bool) == Some(true) {
                    continue;
                }
                let content = v.get("message").and_then(|m| m.get("content"));
                if v.get("isCompactSummary").and_then(Value::as_bool) == Some(true) {
                    let text = match content {
                        Some(Value::String(t)) => t.clone(),
                        _ => tool_result_text(content),
                    };
                    items.push(Item::System { ts, level: "compact".into(), html: markdown(&text) });
                    continue;
                }
                match content {
                    Some(Value::String(t)) => items.extend(user_text_item(&uuid, ts, t, 0)),
                    Some(Value::Array(blocks)) => {
                        let mut text = vec![];
                        let mut images = 0;
                        for b in blocks {
                            match s(b, "type") {
                                Some("text") => text.push(s(b, "text").unwrap_or("")),
                                Some("image") => images += 1,
                                Some("tool_result") => {
                                    let id = s(b, "tool_use_id").unwrap_or("");
                                    let (body, truncated) = cut(&tool_result_text(b.get("content")), MAX_TOOL_CHARS);
                                    let res = ToolResult {
                                        html: plain(&body),
                                        is_error: b.get("is_error").and_then(Value::as_bool).unwrap_or(false),
                                        truncated,
                                    };
                                    match tools.get(id).and_then(|i| items.get_mut(*i)) {
                                        Some(Item::Tool { result, .. }) => *result = Some(res),
                                        _ => items.push(Item::Tool {
                                            id: id.into(),
                                            ts: ts.clone(),
                                            name: "?".into(),
                                            summary: "resultado sem chamada correspondente".into(),
                                            input_html: String::new(),
                                            result: Some(res),
                                        }),
                                    }
                                }
                                _ => {}
                            }
                        }
                        if !text.is_empty() || images > 0 {
                            items.extend(user_text_item(&uuid, ts, &text.join("\n"), images));
                        }
                    }
                    _ => {}
                }
            }
            Some("assistant") => {
                let msg = v.get("message");
                let model = msg.and_then(|m| s(m, "model")).filter(|m| *m != "<synthetic>").map(String::from);
                let Some(blocks) = msg.and_then(|m| m.get("content")).and_then(Value::as_array) else { continue };
                for b in blocks {
                    match s(b, "type") {
                        Some("text") => {
                            let t = s(b, "text").unwrap_or("").trim();
                            if t.is_empty() {
                                continue;
                            }
                            // Linhas seguidas da mesma resposta viram um item só.
                            if let Some(Item::Assistant { uuid: u, html, .. }) = items.last_mut() {
                                if *u == uuid {
                                    html.push_str(&markdown(t));
                                    continue;
                                }
                            }
                            items.push(Item::Assistant { uuid: uuid.clone(), ts: ts.clone(), model: model.clone(), html: markdown(t) });
                        }
                        Some("thinking") => {
                            let t = s(b, "thinking").unwrap_or("").trim();
                            if !t.is_empty() {
                                items.push(Item::Thinking { uuid: uuid.clone(), ts: ts.clone(), html: markdown(t) });
                            }
                        }
                        Some("tool_use") => {
                            let id = s(b, "id").unwrap_or("").to_string();
                            let name = s(b, "name").unwrap_or("?").to_string();
                            let input = b.get("input").cloned().unwrap_or(Value::Null);
                            tools.insert(id.clone(), items.len());
                            items.push(Item::Tool {
                                id,
                                ts: ts.clone(),
                                summary: tool_summary(&name, &input),
                                input_html: tool_input_html(&name, &input),
                                name,
                                result: None,
                            });
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    Transcript { session_id, cwd, items }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn builds_items_and_links_tool_results() {
        let lines = vec![
            json!({"type":"user","uuid":"u1","sessionId":"s1","cwd":"C:\\p","timestamp":"t1","message":{"role":"user","content":"Oi **mundo**"}}),
            json!({"type":"assistant","uuid":"a1","timestamp":"t2","message":{"model":"claude-x","content":[{"type":"thinking","thinking":"pensando"}]}}),
            json!({"type":"assistant","uuid":"a2","timestamp":"t3","message":{"model":"claude-x","content":[{"type":"tool_use","id":"t1","name":"Bash","input":{"command":"ls -la","description":"Listar"}}]}}),
            json!({"type":"user","uuid":"u2","timestamp":"t4","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"a\nb","is_error":false}]}}),
            json!({"type":"assistant","uuid":"a3","timestamp":"t5","message":{"model":"claude-x","content":[{"type":"text","text":"Pronto `x`"}]}}),
            json!({"type":"user","uuid":"u3","isMeta":true,"message":{"content":"meta"}}),
            json!({"type":"user","uuid":"u4","message":{"content":"<command-name>/compact</command-name><command-args></command-args>"}}),
            json!({"type":"system","subtype":"compact_boundary","content":"Conversation compacted","level":"info"}),
            json!({"type":"assistant","uuid":"a4","isSidechain":true,"message":{"content":[{"type":"text","text":"sub"}]}}),
        ];
        let t = build(&lines);
        assert_eq!(t.session_id.as_deref(), Some("s1"));
        assert_eq!(t.items.len(), 6, "{:#?}", t.items);
        assert!(matches!(&t.items[0], Item::User { html, .. } if html.contains("<strong>mundo</strong>")));
        assert!(matches!(&t.items[1], Item::Thinking { .. }));
        match &t.items[2] {
            Item::Tool { name, summary, result, input_html, .. } => {
                assert_eq!(name, "Bash");
                assert_eq!(summary, "Listar");
                assert!(input_html.contains("data-lang=\"bash\""));
                assert!(result.as_ref().is_some_and(|r| r.html.contains("a\nb") && !r.is_error));
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(&t.items[3], Item::Assistant { model: Some(m), .. } if m == "claude-x"));
        assert!(matches!(&t.items[4], Item::System { level, html, .. } if level == "command" && html.contains("/compact")));
        assert!(matches!(&t.items[5], Item::System { level, .. } if level == "compact"));
        // Serialização com a tag `kind`.
        let j = serde_json::to_value(&t.items[2]).unwrap();
        assert_eq!(j["kind"], "tool");
    }

    #[test]
    fn sidechain_only_shows_up_when_asked() {
        // Como são as linhas de `subagents/agent-*.jsonl`: tudo com `isSidechain`.
        let lines = vec![
            json!({"type":"user","uuid":"u1","sessionId":"s1","isSidechain":true,"message":{"role":"user","content":"ache o parser"}}),
            json!({"type":"assistant","uuid":"a1","isSidechain":true,"message":{"model":"claude-x","content":[{"type":"text","text":"achei"}]}}),
        ];
        // Na conversa principal elas ficam de fora (o sub-agente tem transcrição própria).
        assert!(build(&lines).items.is_empty());
        // Na aba do sub-agente, aparecem.
        let t = build_with(&lines, true);
        assert_eq!(t.items.len(), 2, "{:#?}", t.items);
        assert!(matches!(&t.items[0], Item::User { .. }));
        assert!(matches!(&t.items[1], Item::Assistant { .. }));
    }

    #[test]
    fn long_tool_output_is_cut() {
        let big = "x".repeat(MAX_TOOL_CHARS + 50);
        let lines = vec![
            json!({"type":"assistant","uuid":"a","message":{"content":[{"type":"tool_use","id":"t","name":"Read","input":{"file_path":"C:\\a.rs"}}]}}),
            json!({"type":"user","uuid":"u","message":{"content":[{"type":"tool_result","tool_use_id":"t","content":[{"type":"text","text":big}]}]}}),
        ];
        let t = build(&lines);
        match &t.items[0] {
            Item::Tool { summary, result: Some(r), .. } => {
                assert_eq!(summary, "C:\\a.rs");
                assert!(r.truncated);
            }
            other => panic!("{other:?}"),
        }
    }
}
