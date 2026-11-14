//! Diff das ferramentas de edição (Edit, MultiEdit, Write) em HTML, para os cards do chat.
//!
//! Fonte preferida: o `structuredPatch` que o CLI devolve em `tool_use_result` (tem os números
//! de linha reais do arquivo). Sem ele (pedido de permissão, resultado ausente), o diff é
//! calculado com o crate `similar` a partir de `old_string`/`new_string` (sem números de linha,
//! porque o trecho não diz em que linha do arquivo está).
//!
//! HTML gerado (classes estilizadas em `ui/styles/chat.css`):
//! `<div class="diff"><div class="diff-head">…</div><div class="diff-body"><table>…</table></div></div>`.

use crate::render::escape;
use serde_json::Value;
use similar::{ChangeTag, TextDiff};

/// Acima disso o diff é cortado (com aviso de quantas linhas faltam).
const MAX_LINES: usize = 800;
/// Linhas de contexto em volta de cada mudança (diff calculado).
const CONTEXT: usize = 3;

/// Uma linha do diff: `+`, `-` ou ` ` (contexto), com os números de linha antigo/novo.
struct Line {
    tag: char,
    old: Option<usize>,
    new: Option<usize>,
    text: String,
}

type Hunk = Vec<Line>;

fn s<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k).and_then(Value::as_str)
}

/// Hunks a partir do `structuredPatch` (`[{oldStart, newStart, lines:["+x","-y"," z"]}]`).
fn from_patch(patch: &[Value]) -> Vec<Hunk> {
    patch
        .iter()
        .map(|h| {
            let mut old = h.get("oldStart").and_then(Value::as_u64).unwrap_or(1) as usize;
            let mut new = h.get("newStart").and_then(Value::as_u64).unwrap_or(1) as usize;
            let mut out = vec![];
            for l in h.get("lines").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
                let mut chars = l.chars();
                let tag = chars.next().unwrap_or(' ');
                let text: String = chars.collect();
                match tag {
                    '+' => {
                        out.push(Line { tag, old: None, new: Some(new), text });
                        new += 1;
                    }
                    '-' => {
                        out.push(Line { tag, old: Some(old), new: None, text });
                        old += 1;
                    }
                    // "\ No newline at end of file": não é conteúdo.
                    '\\' => {}
                    _ => {
                        out.push(Line { tag: ' ', old: Some(old), new: Some(new), text });
                        old += 1;
                        new += 1;
                    }
                }
            }
            out
        })
        .filter(|h: &Hunk| !h.is_empty())
        .collect()
}

/// Hunks calculados entre dois textos. `numbered = false` omite os números de linha.
fn from_texts(old: &str, new: &str, numbered: bool) -> Vec<Hunk> {
    let diff = TextDiff::from_lines(old, new);
    diff.grouped_ops(CONTEXT)
        .iter()
        .map(|group| {
            let mut out = vec![];
            for op in group {
                for ch in diff.iter_changes(op) {
                    let text = ch.value().trim_end_matches(['\n', '\r']).to_string();
                    let num = |i: Option<usize>| if numbered { i.map(|i| i + 1) } else { None };
                    let tag = match ch.tag() {
                        ChangeTag::Insert => '+',
                        ChangeTag::Delete => '-',
                        ChangeTag::Equal => ' ',
                    };
                    out.push(Line { tag, old: num(ch.old_index()), new: num(ch.new_index()), text });
                }
            }
            out
        })
        .collect()
}

/// Arquivo novo: todas as linhas como adição.
fn all_added(content: &str) -> Vec<Hunk> {
    let lines: Vec<Line> = content.lines().enumerate().map(|(i, l)| Line { tag: '+', old: None, new: Some(i + 1), text: l.to_string() }).collect();
    if lines.is_empty() {
        vec![]
    } else {
        vec![lines]
    }
}

fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

/// HTML do diff (cabeçalho com arquivo e contagem + tabela de linhas).
fn render(path: Option<&str>, hunks: &[Hunk], note: Option<&str>) -> String {
    let adds = hunks.iter().flatten().filter(|l| l.tag == '+').count();
    let dels = hunks.iter().flatten().filter(|l| l.tag == '-').count();
    let total: usize = hunks.iter().map(Vec::len).sum();
    let mut html = String::with_capacity(total * 64 + 256);
    html.push_str("<div class=\"diff\"><div class=\"diff-head\">");
    if let Some(p) = path {
        html.push_str(&format!("<span class=\"diff-file\" title=\"{}\">{}</span>", escape(p), escape(file_name(p))));
    }
    if let Some(n) = note {
        html.push_str(&format!("<span class=\"diff-note\">{}</span>", escape(n)));
    }
    html.push_str(&format!("<span class=\"diff-stat\"><span class=\"add\">+{adds}</span> <span class=\"del\">−{dels}</span></span></div>"));
    if total == 0 {
        html.push_str("<div class=\"diff-empty\">sem mudanças de conteúdo</div></div>");
        return html;
    }
    html.push_str("<div class=\"diff-body\"><table>");
    let mut shown = 0usize;
    'outer: for (i, h) in hunks.iter().enumerate() {
        if i > 0 {
            html.push_str("<tr class=\"hunk\"><td class=\"ln\"></td><td class=\"ln\"></td><td class=\"tx\">⋯</td></tr>");
        }
        for l in h {
            if shown >= MAX_LINES {
                html.push_str(&format!(
                    "<tr class=\"hunk\"><td class=\"ln\"></td><td class=\"ln\"></td><td class=\"tx\">… mais {} linha(s)</td></tr>",
                    total - shown
                ));
                break 'outer;
            }
            shown += 1;
            let class = match l.tag {
                '+' => "add",
                '-' => "del",
                _ => "ctx",
            };
            let n = |x: Option<usize>| x.map(|x| x.to_string()).unwrap_or_default();
            html.push_str(&format!(
                "<tr class=\"{class}\"><td class=\"ln\">{}</td><td class=\"ln\">{}</td><td class=\"tx\"><span class=\"sg\">{}</span>{}</td></tr>",
                n(l.old),
                n(l.new),
                l.tag,
                escape(&l.text)
            ));
        }
    }
    html.push_str("</table></div></div>");
    html
}

/// Primeiro número de um intervalo de hunk (`-12,5` ou `+12`).
fn hunk_start(range: &str) -> usize {
    range.trim_start_matches(['-', '+']).split(',').next().and_then(|n| n.parse().ok()).unwrap_or(1)
}

/// HTML de um patch no formato unificado (`git diff`, `git show`), um bloco por arquivo.
/// Usado pelo painel de git; devolve vazio quando o patch não tem arquivo nenhum.
pub fn patch_html(patch: &str) -> String {
    struct File {
        path: String,
        note: Option<&'static str>,
        hunks: Vec<Hunk>,
    }
    let mut files: Vec<File> = vec![];
    let (mut old, mut new) = (1usize, 1usize);
    let mut in_hunk = false;
    for l in patch.lines() {
        if let Some(rest) = l.strip_prefix("diff --git ") {
            // `a/x b/x`: o nome definitivo vem das linhas `+++`/`rename to`; este é o reserva.
            let path = rest.rsplit_once(" b/").map(|(_, b)| b).unwrap_or(rest).to_string();
            files.push(File { path, note: None, hunks: vec![] });
            in_hunk = false;
            continue;
        }
        let Some(f) = files.last_mut() else { continue };
        if let Some(h) = l.strip_prefix("@@ ") {
            let mut parts = h.split(' ');
            old = parts.next().map(hunk_start).unwrap_or(1);
            new = parts.next().map(hunk_start).unwrap_or(1);
            f.hunks.push(vec![]);
            in_hunk = true;
            continue;
        }
        if !in_hunk {
            if let Some(p) = l.strip_prefix("+++ b/").or_else(|| l.strip_prefix("rename to ")) {
                f.path = p.to_string();
            } else if l.starts_with("new file mode") {
                f.note = Some("arquivo novo");
            } else if l.starts_with("deleted file mode") {
                f.note = Some("arquivo apagado");
            } else if l.starts_with("rename from ") {
                f.note = Some("renomeado");
            } else if l.starts_with("Binary files ") || l.starts_with("GIT binary patch") {
                f.note = Some("arquivo binário");
            }
            continue;
        }
        let Some(hunk) = f.hunks.last_mut() else { continue };
        let mut chars = l.chars();
        let tag = chars.next().unwrap_or(' ');
        let text: String = chars.collect();
        match tag {
            '+' => {
                hunk.push(Line { tag, old: None, new: Some(new), text });
                new += 1;
            }
            '-' => {
                hunk.push(Line { tag, old: Some(old), new: None, text });
                old += 1;
            }
            '\\' => {}
            _ => {
                hunk.push(Line { tag: ' ', old: Some(old), new: Some(new), text });
                old += 1;
                new += 1;
            }
        }
    }
    files.iter().map(|f| render(Some(&f.path), &f.hunks, f.note)).collect()
}

/// HTML de um arquivo inteiro como adição (arquivo ainda não rastreado pelo git).
pub fn added_html(path: &str, content: &str) -> String {
    render(Some(path), &all_added(content), Some("arquivo novo"))
}

/// `structuredPatch` não vazio do resultado, se houver.
fn patch_of(result: Option<&Value>) -> Option<&Vec<Value>> {
    result?.get("structuredPatch")?.as_array().filter(|p| !p.is_empty())
}

/// Diff de uma ferramenta de edição. `result` = `tool_use_result` (pode faltar).
/// `None` para ferramentas que não editam arquivos (ou entrada sem os campos esperados).
pub fn tool_diff(name: &str, input: &Value, result: Option<&Value>) -> Option<String> {
    let path = s(input, "file_path").or_else(|| result.and_then(|r| s(r, "filePath")));
    match name {
        "Edit" => {
            if let Some(p) = patch_of(result) {
                return Some(render(path, &from_patch(p), None));
            }
            let (old, new) = (s(input, "old_string")?, s(input, "new_string")?);
            let note = (input.get("replace_all").and_then(Value::as_bool) == Some(true)).then_some("todas as ocorrências");
            Some(render(path, &from_texts(old, new, false), note))
        }
        "MultiEdit" => {
            if let Some(p) = patch_of(result) {
                return Some(render(path, &from_patch(p), None));
            }
            let edits = input.get("edits")?.as_array()?;
            let hunks: Vec<Hunk> = edits.iter().filter_map(|e| Some(from_texts(s(e, "old_string")?, s(e, "new_string")?, false))).flatten().collect();
            Some(render(path, &hunks, Some(&format!("{} edição(ões)", edits.len()))))
        }
        "Write" => {
            if let Some(p) = patch_of(result) {
                return Some(render(path, &from_patch(p), None));
            }
            let content = s(input, "content")?;
            // `originalFile` presente = sobrescrita de arquivo existente: dá para calcular o diff real.
            match result.and_then(|r| s(r, "originalFile")) {
                Some(orig) => Some(render(path, &from_texts(orig, content, true), None)),
                None => Some(render(path, &all_added(content), Some("arquivo novo"))),
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn patch_with_line_numbers() {
        let res = json!({"structuredPatch":[{"oldStart":10,"oldLines":2,"newStart":10,"newLines":2,"lines":[" a","-b","+c"]}]});
        let h = tool_diff("Edit", &json!({"file_path":"C:\\x\\f.rs","old_string":"b","new_string":"c"}), Some(&res)).unwrap();
        assert!(h.contains("<span class=\"add\">+1</span>"), "{h}");
        assert!(h.contains("<td class=\"ln\">11</td><td class=\"ln\"></td>"), "{h}");
        assert!(h.contains(">f.rs<"), "{h}");
    }

    #[test]
    fn computed_and_new_file() {
        let h = tool_diff("Edit", &json!({"old_string":"x\ny\n","new_string":"x\n<z>\n"}), None).unwrap();
        assert!(h.contains("&lt;z&gt;"), "{h}");
        assert!(h.contains("−1"), "{h}");
        let w = tool_diff("Write", &json!({"file_path":"a.txt","content":"1\n2"}), Some(&json!({"type":"create","structuredPatch":[]}))).unwrap();
        assert!(w.contains("+2") && w.contains("arquivo novo"), "{w}");
        assert!(tool_diff("Bash", &json!({"command":"ls"}), None).is_none());
    }

    #[test]
    fn unified_patch() {
        let patch = "diff --git a/src/a.rs b/src/a.rs
index 1..2 100644
--- a/src/a.rs
+++ b/src/a.rs
@@ -10,3 +10,3 @@ fn x() {
 ctx
-velho
+novo <b>
\\ No newline at end of file
diff --git a/img.png b/img.png
new file mode 100644
Binary files /dev/null and b/img.png differ
";
        let h = patch_html(patch);
        assert!(h.contains(">a.rs<") && h.contains(">img.png<"), "{h}");
        assert!(h.contains("<td class=\"ln\">11</td><td class=\"ln\"></td>"), "{h}");
        assert!(h.contains("novo &lt;b&gt;") && h.contains("arquivo binário"), "{h}");
        assert!(!h.contains("No newline"), "{h}");
        assert!(patch_html("").is_empty());
    }
}
