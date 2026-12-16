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

/// Nome da camada de cascata onde o CSS do `syntect` é publicado.
///
/// Serve para o `chat.css` da UI poder reamarrar os escopos comuns (`string`, `keyword`,
/// `entity.name.function`…) às cores do tema **sem** disputa de especificidade: regra fora de
/// camada ganha de regra em camada, por mais específica que a de dentro seja. A alternativa
/// seria contar classes no seletor, e aí cada escopo novo do `syntect` (que pode ter 4 ou 5
/// átomos) voltaria a vencer o tema e a estourar o contraste.
pub const SYNTAX_LAYER: &str = "tandem-syntax";

/// Prefixa cada seletor de `css` com `scope`, sem mexer no corpo das regras, e já tira as
/// declarações de `background-color`.
///
/// **Não** dá para fazer isto com `replace(".sy-", "<scope> .sy-")`. O `syntect` emite um escopo
/// de várias palavras como UMA classe composta (`entity.name.function` sai
/// `.sy-entity.sy-name.sy-function`), então o replace global enfia o escopo no meio dela e
/// produz `.sy-entity:root[…] .sy-name`, que não casa com elemento nenhum — `:root` só é o
/// `<html>`. Era o que acontecia aqui: no modo escuro valiam só os escopos de uma palavra
/// (`comment`, `string`, `keyword`), e todos os compostos ficavam mudos.
///
/// A entrada é a saída do `syntect`, que é plana: comentário `/* … */` no topo e, depois, só
/// regras `seletor[, seletor] { declarações }`. Não há `@media` nem aninhamento para tratar.
fn scope_css(css: &str, scope: &str) -> String {
    let mut out = String::with_capacity(css.len() + css.len() / 4);
    let mut resto = css;
    while let Some(fim) = resto.find('{') {
        let (sel, apos) = (&resto[..fim], &resto[fim + 1..]);
        let Some(fecha) = apos.find('}') else { break };
        let (corpo, depois) = (&apos[..fecha], &apos[fecha + 1..]);
        resto = depois;

        // Tira comentário de bloco que vier antes do seletor (o cabeçalho do syntect).
        let sel = match sel.rfind("*/") {
            Some(i) => &sel[i + 2..],
            None => sel,
        };
        // O fundo do <pre> vem dos tokens do app; do tema só aproveitamos as cores do texto.
        //
        // Regra que trazia `background-color` é descartada INTEIRA, cor e tudo: a cor dela foi
        // escolhida para aquele fundo, e sem ele vira armadilha de contraste. O caso real é
        // `invalid.illegal`, que no `base16-ocean.dark` é cinza-escuro (#2b303b) sobre vermelho;
        // sem o vermelho some no fundo do bloco. Descartada, o trecho herda a cor do tema, que o
        // design system já garante em 4,5:1.
        if corpo.lines().any(|l| l.trim_start().starts_with("background-color")) {
            continue;
        }
        let corpo: Vec<&str> = corpo.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        if corpo.is_empty() {
            continue;
        }
        let selectores: Vec<String> = sel.split(',').map(str::trim).filter(|s| !s.is_empty()).map(|s| format!("{scope} {s}")).collect();
        if selectores.is_empty() {
            continue;
        }
        out.push_str(&selectores.join(", "));
        out.push_str(" { ");
        out.push_str(&corpo.join(" "));
        out.push_str(" }\n");
    }
    out
}

/// CSS das classes de realce, em duas versões: `<html data-mode="dark">` e `data-mode="light"`.
///
/// Quem diz claro/escuro é o `data-mode` do `<html>`, escrito pelo `index.html` já no primeiro
/// quadro e mantido por `stores/theme.ts`. Antes isto usava `prefers-color-scheme`, e o realce
/// seguia o modo do **Windows** em vez do tema do app: num Windows claro com um tema escuro, o
/// código saía com as cores claras sobre fundo escuro.
pub fn syntax_css() -> String {
    static CSS: OnceLock<String> = OnceLock::new();
    CSS.get_or_init(|| {
        let ts = ThemeSet::load_defaults();
        let light = css_for_theme_with_class_style(&ts.themes["InspiredGitHub"], CLASS_STYLE).unwrap_or_default();
        let dark = css_for_theme_with_class_style(&ts.themes["base16-ocean.dark"], CLASS_STYLE).unwrap_or_default();
        format!("@layer {SYNTAX_LAYER} {{\n{}{}}}\n", scope_css(&dark, ":root[data-mode=\"dark\"]"), scope_css(&light, ":root[data-mode=\"light\"]"),)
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
    }

    /// O escopo tem de ir na FRENTE do seletor inteiro, e nunca no meio de uma classe composta.
    ///
    /// Este é o teste que faltava: a versão anterior fazia `replace(".sy-", "<scope> .sy-")` e
    /// quebrava todo escopo de mais de uma palavra, deixando metade da paleta muda no escuro.
    #[test]
    fn scope_css_prefixa_o_seletor_inteiro() {
        let css = "/* tema */
.sy-code {
 color: #111;
 background-color: #fff;
}

.sy-entity.sy-name.sy-function, .sy-support.sy-function {
 color: #222;
}
";
        let out = scope_css(css, ":root[data-mode=\"dark\"]");
        // A regra com `background-color` sai inteira, e com ela a cor que dependia daquele fundo.
        assert!(!out.contains("#111"), "{out}");
        assert!(out.contains(":root[data-mode=\"dark\"] .sy-entity.sy-name.sy-function"), "{out}");
        assert!(out.contains(":root[data-mode=\"dark\"] .sy-support.sy-function"), "{out}");
        // Nada de escopo no meio da classe composta, e nada de comentário virando seletor.
        assert!(!out.contains(".sy-entity:root"), "{out}");
        assert!(!out.contains("tema"), "{out}");
        // O fundo continua vindo dos tokens do app.
        assert!(!out.contains("background-color"), "{out}");
        assert!(out.contains("#222"), "{out}");
    }

    /// Claro/escuro vem do `data-mode`, e o CSS do realce fica numa camada que o tema vence.
    #[test]
    fn syntax_css_usa_data_mode_e_camada() {
        let css = syntax_css();
        assert!(css.starts_with(&format!("@layer {SYNTAX_LAYER} {{")), "{}", &css[..80]);
        assert!(css.contains(":root[data-mode=\"dark\"] .sy-"), "falta o escuro");
        assert!(css.contains(":root[data-mode=\"light\"] .sy-"), "falta o claro");
        // O modo do Windows não manda no realce: quem manda é o tema do app.
        assert!(!css.contains("prefers-color-scheme"), "voltou a seguir o Windows");
        // Escopo composto de verdade, na paleta real (não só no teste sintético acima).
        assert!(css.contains(":root[data-mode=\"dark\"] .sy-entity.sy-name"), "escopo composto morreu");
    }

    #[test]
    fn unknown_language_is_escaped() {
        let h = code_block("<b>x</b>", Some("naoexiste"));
        assert!(h.contains("&lt;b&gt;"));
    }
}
