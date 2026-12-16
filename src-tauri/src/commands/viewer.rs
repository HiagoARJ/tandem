//! Visualizador de arquivos: abre numa aba do Tandem o que o painel "Arquivos" lista (o que o
//! Claude Code gera durante a conversa), como o Office Viewer do VS Code.
//!
//! O tipo sai da extensão (e do cabeçalho, no SQLite); cada tipo vem no formato que a tela usa:
//! - markdown -> HTML pelo mesmo renderizador do chat ([`crate::render::markdown`]);
//! - texto e código -> HTML com realce ([`crate::render::code_block`]);
//! - HTML e CSV -> o texto cru (a tela mostra o HTML num `iframe` isolado e o CSV como tabela);
//! - imagem e docx -> os bytes crus ([`file_bytes`]), que viram `blob:` / passam pelo `mammoth`;
//! - planilha -> as células, lidas pelo `calamine` ([`file_sheet`]);
//! - SQLite -> tabelas e linhas, com o banco aberto SÓ PARA LEITURA ([`file_db_tables`]).
//!
//! Só lê arquivo dentro das pastas de contexto (`context::inside_roots`): a temporária do CLI e
//! o `projects/` das contas. Nada aqui escreve, executa ou abre programa externo.

use super::context::inside_roots;
use crate::error::CmdResult;
use crate::state::blocking;
use anyhow::{bail, Context, Result};
use calamine::{open_workbook_auto, Data, Reader};
use rusqlite::{Connection, OpenFlags};
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;
use tauri::{AppHandle, Runtime};

/// Texto maior que isto chega cortado (o resto fica para o programa padrão).
const MAX_TEXT: usize = 2 * 1024 * 1024;
/// Imagem/docx maior que isto não é carregado.
const MAX_BYTES: u64 = 40 * 1024 * 1024;
/// Planilha: linhas e colunas mostradas por aba.
const MAX_ROWS: usize = 2000;
const MAX_COLS: usize = 80;
/// SQLite: linhas por página.
const PAGE_ROWS: i64 = 200;

#[derive(Debug, Clone, Serialize)]
pub struct FileInfo {
    pub name: String,
    pub path: String,
    pub size: u64,
    pub modified_ms: u64,
    /// `markdown` | `html` | `image` | `docx` | `sheet` | `csv` | `sqlite` | `text` | `pdf` | `binary`.
    pub kind: String,
    /// Linguagem para o realce (a extensão), quando é texto.
    pub lang: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Rendered {
    /// HTML pronto (markdown e texto); vazio em HTML e CSV.
    pub html: String,
    /// O texto do arquivo (cortado em [`MAX_TEXT`]).
    pub source: String,
    pub truncated: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Sheet {
    pub name: String,
    pub rows: Vec<Vec<String>>,
    pub total_rows: usize,
    pub total_cols: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct DbTable {
    pub name: String,
    /// `table` | `view`.
    pub kind: String,
    pub sql: String,
    pub count: Option<i64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct DbRows {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub total: i64,
    pub offset: i64,
}

fn ext(p: &Path) -> String {
    p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// Tipo do arquivo pela extensão; sem extensão conhecida, olha os primeiros bytes.
fn kind_of(p: &Path) -> (String, Option<String>) {
    let e = ext(p);
    let k = match e.as_str() {
        "md" | "markdown" | "mdx" => "markdown",
        "html" | "htm" => "html",
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "ico" | "avif" => "image",
        "docx" => "docx",
        "xlsx" | "xlsm" | "xlsb" | "xls" | "ods" => "sheet",
        "csv" | "tsv" => "csv",
        "db" | "sqlite" | "sqlite3" | "db3" => "sqlite",
        "pdf" => "pdf",
        _ => {
            let mut cabeca = [0u8; 512];
            let n = std::fs::File::open(p).and_then(|mut f| std::io::Read::read(&mut f, &mut cabeca)).unwrap_or(0);
            let cabeca = &cabeca[..n];
            if cabeca.starts_with(b"SQLite format 3\0") {
                "sqlite"
            } else if cabeca.contains(&0) {
                "binary"
            } else {
                "text"
            }
        }
    };
    let lang = matches!(k, "text").then(|| if e.is_empty() { "txt".to_string() } else { e });
    (k.to_string(), lang)
}

/// Caminho conferido: arquivo existente dentro das pastas de contexto.
fn checked<R: Runtime>(app: &AppHandle<R>, path: &str) -> Result<PathBuf> {
    let p = PathBuf::from(path);
    if !p.is_file() || !inside_roots(app, path) {
        bail!("arquivo fora das pastas de contexto: {path}");
    }
    Ok(p)
}

fn info(p: &Path) -> Result<FileInfo> {
    let meta = std::fs::metadata(p)?;
    let (kind, lang) = kind_of(p);
    Ok(FileInfo {
        name: p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
        path: p.to_string_lossy().into_owned(),
        size: meta.len(),
        modified_ms: meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_millis() as u64).unwrap_or(0),
        kind,
        lang,
    })
}

fn read_text(p: &Path) -> Result<(String, bool)> {
    let bytes = std::fs::read(p)?;
    let truncated = bytes.len() > MAX_TEXT;
    let corte = if truncated { &bytes[..MAX_TEXT] } else { &bytes[..] };
    // Sem BOM e sem quebrar caractere no corte.
    let corte = corte.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(corte);
    Ok((String::from_utf8_lossy(corte).into_owned(), truncated))
}

fn render(p: &Path) -> Result<Rendered> {
    let (kind, lang) = kind_of(p);
    let (source, truncated) = read_text(p)?;
    let html = match kind.as_str() {
        "markdown" => crate::render::markdown(&source),
        "text" => crate::render::code_block(&source, lang.as_deref()),
        _ => String::new(),
    };
    Ok(Rendered { html, source, truncated })
}

fn cell(d: &Data) -> String {
    match d {
        Data::Empty => String::new(),
        Data::String(s) => s.clone(),
        Data::Float(f) => {
            if f.fract() == 0.0 && f.abs() < 1e15 {
                format!("{}", *f as i64)
            } else {
                f.to_string()
            }
        }
        Data::Int(i) => i.to_string(),
        Data::Bool(b) => if *b { "VERDADEIRO" } else { "FALSO" }.to_string(),
        Data::DateTime(dt) if dt.is_datetime() => {
            let (a, m, d, h, min, _, _) = dt.to_ymd_hms_milli();
            if h == 0 && min == 0 {
                format!("{d:02}/{m:02}/{a}")
            } else {
                format!("{d:02}/{m:02}/{a} {h:02}:{min:02}")
            }
        }
        Data::DateTime(dt) => dt.to_string(),
        Data::DateTimeIso(s) | Data::DurationIso(s) => s.clone(),
        Data::Error(e) => format!("#{e:?}"),
    }
}

fn sheets(p: &Path) -> Result<Vec<Sheet>> {
    let mut wb = open_workbook_auto(p).context("não consegui abrir a planilha")?;
    let mut out = vec![];
    for name in wb.sheet_names().to_vec() {
        let Ok(range) = wb.worksheet_range(&name) else { continue };
        let (total_rows, total_cols) = range.get_size();
        let rows = range.rows().take(MAX_ROWS).map(|r| r.iter().take(MAX_COLS).map(cell).collect()).collect();
        out.push(Sheet { name, rows, total_rows, total_cols });
    }
    Ok(out)
}

/// Banco aberto só para leitura: nenhum comando daqui altera o arquivo.
fn open_db(p: &Path) -> Result<Connection> {
    let c = Connection::open_with_flags(p, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .context("não consegui abrir o banco SQLite")?;
    c.execute_batch("PRAGMA query_only = ON;")?;
    Ok(c)
}

fn quote_ident(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn db_tables(p: &Path) -> Result<Vec<DbTable>> {
    let c = open_db(p)?;
    let mut st = c.prepare(
        "SELECT name, type, COALESCE(sql, '') FROM sqlite_master WHERE type IN ('table','view') AND name NOT LIKE 'sqlite_%' ORDER BY type, name",
    )?;
    let lista: Vec<(String, String, String)> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>()?;
    Ok(lista
        .into_iter()
        .map(|(name, kind, sql)| {
            let count = c.query_row(&format!("SELECT COUNT(*) FROM {}", quote_ident(&name)), [], |r| r.get(0)).ok();
            DbTable { name, kind, sql, count }
        })
        .collect())
}

fn db_rows(p: &Path, table: &str, offset: i64) -> Result<DbRows> {
    let c = open_db(p)?;
    // O nome vem da interface: só vale se for uma tabela/visão que existe no banco.
    let existe: bool =
        c.query_row("SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type IN ('table','view') AND name = ?1)", [table], |r| r.get(0))?;
    if !existe {
        bail!("a tabela '{table}' não existe neste banco");
    }
    let alvo = quote_ident(table);
    let total: i64 = c.query_row(&format!("SELECT COUNT(*) FROM {alvo}"), [], |r| r.get(0))?;
    let offset = offset.clamp(0, total.max(0));
    let mut st = c.prepare(&format!("SELECT * FROM {alvo} LIMIT {PAGE_ROWS} OFFSET {offset}"))?;
    let columns: Vec<String> = st.column_names().iter().map(|s| s.to_string()).collect();
    let n = columns.len();
    let rows = st
        .query_map([], |r| {
            (0..n)
                .map(|i| {
                    Ok(match r.get_ref(i)? {
                        rusqlite::types::ValueRef::Null => "NULL".to_string(),
                        rusqlite::types::ValueRef::Integer(v) => v.to_string(),
                        rusqlite::types::ValueRef::Real(v) => v.to_string(),
                        rusqlite::types::ValueRef::Text(t) => String::from_utf8_lossy(t).chars().take(2000).collect(),
                        rusqlite::types::ValueRef::Blob(b) => format!("<blob {} bytes>", b.len()),
                    })
                })
                .collect::<Result<Vec<String>, _>>()
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(DbRows { columns, rows, total, offset })
}

// ---------------------------------------------------------------------------------------------
// Comandos
// ---------------------------------------------------------------------------------------------

/// Nome, tamanho e tipo do arquivo.
#[tauri::command(rename_all = "snake_case")]
pub async fn file_info<R: Runtime>(app: AppHandle<R>, path: String) -> CmdResult<FileInfo> {
    blocking(move || info(&checked(&app, &path)?)).await
}

/// Markdown e texto já em HTML; HTML e CSV como texto cru.
#[tauri::command(rename_all = "snake_case")]
pub async fn file_render<R: Runtime>(app: AppHandle<R>, path: String) -> CmdResult<Rendered> {
    blocking(move || render(&checked(&app, &path)?)).await
}

/// Bytes crus (imagem, docx): chegam à interface como `ArrayBuffer`, sem base64.
#[tauri::command(rename_all = "snake_case")]
pub async fn file_bytes<R: Runtime>(app: AppHandle<R>, path: String) -> CmdResult<tauri::ipc::Response> {
    let bytes = blocking(move || {
        let p = checked(&app, &path)?;
        if std::fs::metadata(&p)?.len() > MAX_BYTES {
            bail!("arquivo grande demais para o visualizador (mais de {} MB)", MAX_BYTES / 1024 / 1024);
        }
        Ok(std::fs::read(&p)?)
    })
    .await?;
    Ok(tauri::ipc::Response::new(bytes))
}

/// Abas da planilha com as células (até [`MAX_ROWS`] × [`MAX_COLS`]).
#[tauri::command(rename_all = "snake_case")]
pub async fn file_sheet<R: Runtime>(app: AppHandle<R>, path: String) -> CmdResult<Vec<Sheet>> {
    blocking(move || sheets(&checked(&app, &path)?)).await
}

/// Tabelas e visões do banco SQLite, com a contagem de linhas.
#[tauri::command(rename_all = "snake_case")]
pub async fn file_db_tables<R: Runtime>(app: AppHandle<R>, path: String) -> CmdResult<Vec<DbTable>> {
    blocking(move || db_tables(&checked(&app, &path)?)).await
}

/// Uma página de linhas de uma tabela do banco.
#[tauri::command(rename_all = "snake_case")]
pub async fn file_db_rows<R: Runtime>(app: AppHandle<R>, path: String, table: String, offset: i64) -> CmdResult<DbRows> {
    blocking(move || db_rows(&checked(&app, &path)?, &table, offset)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_by_extension_and_content() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        let w = |n: &str, b: &[u8]| {
            std::fs::write(d.join(n), b).unwrap();
            d.join(n)
        };
        assert_eq!(kind_of(&w("a.md", b"# oi")).0, "markdown");
        assert_eq!(kind_of(&w("b.PNG", b"x")).0, "image");
        assert_eq!(kind_of(&w("c.py", b"print(1)")), ("text".into(), Some("py".into())));
        assert_eq!(kind_of(&w("sem_ext", b"texto puro")).0, "text");
        assert_eq!(kind_of(&w("bin", b"\x00\x01\x02")).0, "binary");
        assert_eq!(kind_of(&w("banco", b"SQLite format 3\0resto")).0, "sqlite");
    }

    #[test]
    fn sqlite_is_read_only_and_pages() {
        let tmp = tempfile::tempdir().unwrap();
        let p = tmp.path().join("t.db");
        {
            let c = Connection::open(&p).unwrap();
            c.execute_batch("CREATE TABLE \"nome com espaço\" (id INTEGER, txt TEXT); CREATE VIEW v AS SELECT 1 AS um;").unwrap();
            for i in 0..250 {
                c.execute("INSERT INTO \"nome com espaço\" VALUES (?1, ?2)", rusqlite::params![i, format!("linha {i}")]).unwrap();
            }
        }
        let t = db_tables(&p).unwrap();
        assert_eq!(
            t.iter().map(|x| (x.name.as_str(), x.kind.as_str(), x.count)).collect::<Vec<_>>(),
            vec![("nome com espaço", "table", Some(250)), ("v", "view", Some(1))]
        );
        let pagina = db_rows(&p, "nome com espaço", 200).unwrap();
        assert_eq!((pagina.total, pagina.rows.len(), pagina.columns.clone()), (250, 50, vec!["id".to_string(), "txt".to_string()]));
        assert!(db_rows(&p, "x; DROP TABLE v", 0).is_err());
        // Somente leitura de verdade: escrever pela conexão do visualizador falha.
        assert!(open_db(&p).unwrap().execute("DELETE FROM v", []).is_err());
    }

    #[test]
    fn markdown_and_code_render() {
        let tmp = tempfile::tempdir().unwrap();
        let md = tmp.path().join("r.md");
        std::fs::write(&md, "# Título\n\n| a | b |\n|---|---|\n| 1 | 2 |").unwrap();
        let r = render(&md).unwrap();
        assert!(r.html.contains("<h1") && r.html.contains("<table>") && !r.truncated);
        let py = tmp.path().join("s.py");
        std::fs::write(&py, "def f():\n    return 1\n").unwrap();
        assert!(render(&py).unwrap().html.contains("data-lang=\"py\""));
    }
}

command_group!(file_info, file_render, file_bytes, file_sheet, file_db_tables, file_db_rows);
