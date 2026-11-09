//! Renderização para a UI: markdown -> HTML seguro (pulldown-cmark) e realce de código
//! com classes CSS (syntect, prefixo `sy-`). O CSS das classes vem de [`syntax_css`].
//!
//! Segurança: o HTML vai para `inner_html` numa WebView que tem acesso aos comandos do app.
//! Por isso o HTML cru do markdown é **escapado** (vira texto), os links só aceitam
//! http/https/mailto/âncora e as imagens viram links.

use pulldown_cmark::{html, CodeBlockKind, CowStr, Event, Options, Parser, Tag, TagEnd};
use std::sync::OnceLock;
use syntect::highlighting::ThemeSet;
use syntect::html::{css_for_theme_with_class_style, ClassStyle, ClassedHTMLGenerator};
use syntect::parsing::SyntaxSet;
use syntect::util::LinesWithEndings;

const CLASS_STYLE: ClassStyle = ClassStyle::SpacedPrefixed { prefix: "sy-" };
/// Acima disso o realce é pulado (fica só o texto escapado), para não travar em blocos enormes.
const MAX_HIGHLIGHT_BYTES: usize = 200_000;

fn syntaxes() -> &'static SyntaxSet {
    static S: OnceLock<SyntaxSet> = OnceLock::new();
    S.get_or_init(SyntaxSet::load_defaults_newlines)
}

/// Escapa texto para HTML.
pub fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 16);
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// Bloco de código realçado: `<pre class="code" data-lang="x"><code class="language-x">...</code></pre>`.
/// `lang` aceita o token do markdown (`rust`, `ts`, `json`...) ou uma extensão de arquivo.
pub fn code_block(code: &str, lang: Option<&str>) -> String {
    let lang = lang.map(|l| l.split([',', ' ', '{']).next().unwrap_or("").trim()).filter(|l| !l.is_empty());
    let ss = syntaxes();
    let syntax = lang.and_then(|l| ss.find_syntax_by_token(l));
    let label = lang.map(|l| format!(" data-lang=\"{}\"", escape(l))).unwrap_or_default();
    let class = lang.map(|l| format!(" class=\"language-{}\"", escape(l))).unwrap_or_default();
    let body = match syntax {
        Some(syn) if code.len() <= MAX_HIGHLIGHT_BYTES => {
            let mut g = ClassedHTMLGenerator::new_with_class_style(syn, ss, CLASS_STYLE);
            let ok = LinesWithEndings::from(code).all(|l| g.parse_html_for_line_which_includes_newline(l).is_ok());
            if ok {
                g.finalize()
            } else {
                escape(code)
            }
        }
        _ => escape(code),
    };
    format!("<pre class=\"code\"{label}><code{class}>{body}</code></pre>")
}

fn safe_url(url: &str) -> bool {
    let u = url.trim().to_ascii_lowercase();
    u.starts_with("http://") || u.starts_with("https://") || u.starts_with("mailto:") || u.starts_with('#')
}

/// Markdown (GFM: tabelas, tachado, listas de tarefa, notas) -> HTML seguro.
pub fn markdown(src: &str) -> String {
    let opts = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS | Options::ENABLE_FOOTNOTES;
    let mut events: Vec<Event> = Vec::new();
    // Bloco de código em andamento: (linguagem, conteúdo).
    let mut code: Option<(Option<String>, String)> = None;
    let mut in_image = 0usize;
    for ev in Parser::new_ext(src, opts) {
        if let Some((_, buf)) = code.as_mut() {
            match ev {
                Event::Text(t) => buf.push_str(&t),
                Event::End(TagEnd::CodeBlock) => {
                    let (lang, buf) = code.take().unwrap();
                    events.push(Event::Html(CowStr::from(code_block(&buf, lang.as_deref()))));
                }
                _ => {}
            }
            continue;
        }
        match ev {
            Event::Start(Tag::CodeBlock(kind)) => {
                let lang = match kind {
                    CodeBlockKind::Fenced(l) if !l.is_empty() => Some(l.to_string()),
                    _ => None,
                };
                code = Some((lang, String::new()));
            }
            // HTML cru vira texto visível (o `push_html` escapa `Text`).
            Event::Html(h) | Event::InlineHtml(h) => events.push(Event::Text(h)),
            Event::Start(Tag::Link { link_type, dest_url, title, id }) => {
                let dest_url = if safe_url(&dest_url) { dest_url } else { CowStr::from("#") };
                events.push(Event::Start(Tag::Link { link_type, dest_url, title, id }));
            }
            // Imagem: mostra o texto alternativo como link (não carrega nada remoto).
            Event::Start(Tag::Image { link_type, dest_url, title, id }) => {
                in_image += 1;
                let dest_url = if safe_url(&dest_url) { dest_url } else { CowStr::from("#") };
                events.push(Event::Start(Tag::Link { link_type, dest_url, title, id }));
            }
            Event::End(TagEnd::Image) if in_image > 0 => {
                in_image -= 1;
                events.push(Event::End(TagEnd::Link));
            }
            other => events.push(other),
        }
    }
    let mut out = String::with_capacity(src.len() * 3 / 2);
    html::push_html(&mut out, events.into_iter());
    // Links externos abrem fora do app (a UI intercepta `a[target=_blank]`).
    out.replace("<a href=\"http", "<a target=\"_blank\" rel=\"noopener\" href=\"http")
}

/// Texto puro (saída de ferramenta etc.) como `<pre class="plain">` escapado.
pub fn plain(text: &str) -> String {
    format!("<pre class=\"plain\">{}</pre>", escape(text))
}

/// CSS das classes de realce: tema claro por padrão e escuro em `prefers-color-scheme: dark`
/// (a menos que `<html data-theme="light">`) ou quando `<html data-theme="dark">`.
pub fn syntax_css() -> String {
    static CSS: OnceLock<String> = OnceLock::new();
    CSS.get_or_init(|| {
        let ts = ThemeSet::load_defaults();
        let light = css_for_theme_with_class_style(&ts.themes["InspiredGitHub"], CLASS_STYLE).unwrap_or_default();
        let dark = css_for_theme_with_class_style(&ts.themes["base16-ocean.dark"], CLASS_STYLE).unwrap_or_default();
        // O fundo do <pre> vem dos tokens do app; do tema só aproveitamos as cores do texto.
        let strip_bg = |css: &str| css.lines().filter(|l| !l.trim_start().starts_with("background-color")).collect::<Vec<_>>().join("\n");
        let scoped = |css: &str, scope: &str| strip_bg(css).replace(".sy-", &format!("{scope} .sy-"));
        format!(
            "{}\n@media (prefers-color-scheme: dark) {{\n{}\n}}\n{}\n{}\n",
            strip_bg(&light),
            scoped(&dark, ":root:not([data-theme=\"light\"])"),
            scoped(&dark, ":root[data-theme=\"dark\"]"),
            scoped(&light, ":root[data-theme=\"light\"]"),
        )
    })
    .clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_raw_html_and_bad_links() {
        let h = markdown("oi <script>alert(1)</script> [x](javascript:alert(1)) ![img](http://e.com/a.png)");
        assert!(!h.contains("<script>"), "{h}");
        assert!(h.contains("&lt;script&gt;"), "{h}");
        assert!(h.contains("href=\"#\""), "{h}");
        assert!(!h.contains("<img"), "{h}");
    }

    #[test]
    fn highlights_code_with_classes() {
        let h = markdown("```rust\nfn main() { let x = 1; }\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |");
        assert!(h.contains("<pre class=\"code\" data-lang=\"rust\">"), "{h}");
        assert!(h.contains("sy-"), "{h}");
        assert!(h.contains("<table>"), "{h}");
        assert!(syntax_css().contains("prefers-color-scheme"));
    }

    #[test]
    fn unknown_language_is_escaped() {
        let h = code_block("<b>x</b>", Some("naoexiste"));
        assert!(h.contains("&lt;b&gt;"));
    }
}
