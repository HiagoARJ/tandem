//! Arquivos `.env` de um repositório: listar, ler e gravar, para o editor que abre como aba.
//!
//! Esses arquivos guardam segredo (chaves de API, senhas de banco), então as três regras abaixo
//! não são detalhe:
//!
//! 1. **O caminho é validado aqui, não no JS.** Só se lê e grava arquivo cujo NOME é de `.env`
//!    e que fica DENTRO do repositório pedido, depois de resolver `..` e links simbólicos. Sem
//!    isso, estes comandos virariam "leia/escreva qualquer arquivo do disco" para uma interface
//!    comprometida.
//! 2. **O conteúdo nunca vai para log, toast de erro ou evento.** Mensagem de erro cita o
//!    caminho, jamais o texto do arquivo.
//! 3. **Gravar é atômico e conservador:** escreve num temporário ao lado e renomeia, mantém o
//!    fim de linha que o arquivo já usava (CRLF ou LF) e recusa se o arquivo mudou no disco
//!    desde a leitura — outro programa (ou o próprio Claude) pode ter mexido nele.

use crate::error::CmdResult;
use crate::git;
use crate::state::blocking;
use anyhow::{bail, Context, Result};
use serde::Serialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Pastas que nunca têm `.env` de interesse e custam caro de varrer.
const SKIP_DIRS: [&str; 14] =
    [".git", "node_modules", "target", "dist", "build", "out", ".next", ".nuxt", "vendor", ".venv", "venv", "__pycache__", ".turbo", ".cache"];
/// Profundidade máxima da varredura (monorepo: `apps/x/packages/y/.env` cabe).
const MAX_DEPTH: usize = 6;
/// Teto de arquivos listados: acima disso é varredura de pasta errada, não projeto.
const MAX_FILES: usize = 200;
/// Um `.env` de verdade tem poucos KB. Acima disso não é texto para editar à mão.
const MAX_SIZE: u64 = 1 << 20;

/// Um arquivo `.env` achado no repositório.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct EnvFile {
    /// Caminho relativo à raiz do repositório, com `/`.
    pub path: String,
    pub size: u64,
    /// Modificação, em milissegundos desde a época.
    pub modified_ms: i64,
    /// O arquivo está VERSIONADO no Git. Para `.env` com segredo isso costuma ser um erro
    /// (o esperado é estar no `.gitignore`), então a interface avisa.
    pub tracked: bool,
}

/// Conteúdo de um `.env`, com o que é preciso para gravar de volta sem estragar nada.
#[derive(Debug, Clone, Serialize)]
pub struct EnvContent {
    pub path: String,
    /// Texto com fim de linha normalizado para `\n` (o `<textarea>` trabalha assim).
    pub text: String,
    /// Modificação lida junto com o texto. Volta no `env_write` para detectar edição concorrente.
    pub modified_ms: i64,
    pub tracked: bool,
}

/// O nome é de arquivo de ambiente? `.env`, `.env.local`, `.env.production`, `prod.env`…
/// Fica de fora o que só PARECE: `.envrc` (direnv, é script de shell) e `.environment`.
pub fn is_env_name(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n == ".env" || n.starts_with(".env.") || (n.ends_with(".env") && n.len() > 4)
}

fn modified_ms(md: &std::fs::Metadata) -> i64 {
    md.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Resolve `rel` dentro de `repo` e confere as duas condições: nome de `.env` e dentro do
/// repositório (depois de canonizar, para `..` e link simbólico não escaparem).
fn checked(repo: &Path, rel: &str) -> Result<PathBuf> {
    let relp = Path::new(rel);
    if rel.is_empty() || relp.is_absolute() || relp.components().any(|c| !matches!(c, std::path::Component::Normal(_))) {
        bail!("caminho inválido: {rel}");
    }
    let nome = relp.file_name().and_then(|n| n.to_str()).unwrap_or("");
    if !is_env_name(nome) {
        bail!("não é um arquivo .env: {rel}");
    }
    let raiz = repo.canonicalize().with_context(|| format!("repositório não encontrado: {}", repo.display()))?;
    let alvo = raiz.join(relp).canonicalize().with_context(|| format!("arquivo não encontrado: {rel}"))?;
    if !alvo.starts_with(&raiz) {
        bail!("o arquivo fica fora do repositório: {rel}");
    }
    Ok(alvo)
}

/// Caminhos (relativos, com `/`) que o Git versiona, dentre `rels`. Fora de um repositório Git
/// ou em caso de erro, devolve vazio: "versionado" é aviso, não pode impedir a edição.
fn tracked_among(repo: &Path, rels: &[String]) -> HashSet<String> {
    if rels.is_empty() {
        return HashSet::new();
    }
    let mut args = vec!["ls-files", "--"];
    args.extend(rels.iter().map(String::as_str));
    git::git(repo, &args).map(|out| out.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect()).unwrap_or_default()
}

/// Varre o repositório atrás de arquivos `.env`. Não respeita o `.gitignore` de propósito:
/// `.env` com segredo é justamente o que o `.gitignore` esconde.
pub fn list(repo: &Path) -> Result<Vec<EnvFile>> {
    let mut out = vec![];
    let mut pilha = vec![(repo.to_path_buf(), 0usize)];
    while let Some((dir, nivel)) = pilha.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let Ok(ft) = e.file_type() else { continue };
            let nome = e.file_name().to_string_lossy().to_string();
            if ft.is_dir() {
                if nivel < MAX_DEPTH && !SKIP_DIRS.contains(&nome.as_str()) {
                    pilha.push((e.path(), nivel + 1));
                }
            } else if ft.is_file() && is_env_name(&nome) {
                let Ok(md) = e.metadata() else { continue };
                let Ok(rel) = e.path().strip_prefix(repo).map(|p| p.to_string_lossy().replace('\\', "/")) else { continue };
                out.push(EnvFile { path: rel, size: md.len(), modified_ms: modified_ms(&md), tracked: false });
                if out.len() >= MAX_FILES {
                    break;
                }
            }
        }
        if out.len() >= MAX_FILES {
            break;
        }
    }
    // Raiz primeiro, depois por pasta: o `.env` principal é o que mais se edita.
    out.sort_by(|a, b| (a.path.matches('/').count(), &a.path).cmp(&(b.path.matches('/').count(), &b.path)));
    let versionados = tracked_among(repo, &out.iter().map(|f| f.path.clone()).collect::<Vec<_>>());
    for f in &mut out {
        f.tracked = versionados.contains(&f.path);
    }
    Ok(out)
}

pub fn read(repo: &Path, rel: &str) -> Result<EnvContent> {
    let p = checked(repo, rel)?;
    let md = std::fs::metadata(&p)?;
    if md.len() > MAX_SIZE {
        bail!("{rel} tem {} KB: grande demais para editar aqui", md.len() / 1024);
    }
    let bytes = std::fs::read(&p).with_context(|| format!("lendo {rel}"))?;
    let Ok(text) = String::from_utf8(bytes) else { bail!("{rel} não é texto UTF-8") };
    let tracked = !tracked_among(repo, &[rel.replace('\\', "/")]).is_empty();
    Ok(EnvContent { path: rel.replace('\\', "/"), text: text.replace("\r\n", "\n"), modified_ms: modified_ms(&md), tracked })
}

/// Grava `text` em `rel`. `expected_ms` é a modificação que a interface leu; se o arquivo mudou
/// desde então, recusa em vez de atropelar a edição de outro programa.
pub fn write(repo: &Path, rel: &str, text: &str, expected_ms: i64) -> Result<EnvContent> {
    let p = checked(repo, rel)?;
    let md = std::fs::metadata(&p)?;
    if modified_ms(&md) != expected_ms {
        bail!("{rel} mudou no disco desde que foi aberto. Recarregue o arquivo antes de salvar.");
    }
    if text.len() as u64 > MAX_SIZE {
        bail!("texto grande demais para um .env");
    }
    // Mantém o fim de linha que o arquivo já usava: trocar CRLF por LF num projeto Windows
    // apareceria como "o arquivo inteiro mudou" no diff de quem versiona um `.env.example`.
    let antes = std::fs::read(&p).unwrap_or_default();
    let crlf = antes.windows(2).any(|w| w == b"\r\n");
    let limpo = text.replace("\r\n", "\n");
    let final_ = if crlf { limpo.replace('\n', "\r\n") } else { limpo };

    // Temporário ao lado (mesmo volume) + rename: nunca fica um `.env` pela metade no disco.
    let tmp = p.with_file_name(format!("{}.tandem-tmp", p.file_name().and_then(|n| n.to_str()).unwrap_or("env")));
    std::fs::write(&tmp, final_.as_bytes()).with_context(|| format!("gravando {rel}"))?;
    if let Err(e) = std::fs::rename(&tmp, &p) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e).with_context(|| format!("gravando {rel}"));
    }
    read(repo, rel)
}

#[tauri::command(rename_all = "snake_case")]
pub async fn env_list(repo: String) -> CmdResult<Vec<EnvFile>> {
    blocking(move || list(Path::new(&repo))).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn env_read(repo: String, path: String) -> CmdResult<EnvContent> {
    blocking(move || read(Path::new(&repo), &path)).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn env_write(repo: String, path: String, text: String, expected_ms: i64) -> CmdResult<EnvContent> {
    blocking(move || write(Path::new(&repo), &path, &text, expected_ms)).await
}

pub fn setup<R: tauri::Runtime>(_app: &mut tauri::App<R>) -> Result<()> {
    Ok(())
}

command_group!(env_list, env_read, env_write);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_names() {
        for sim in [".env", ".env.local", ".env.production", ".ENV", "prod.env", "docker.env", ".env.example"] {
            assert!(is_env_name(sim), "{sim}");
        }
        // `.envrc` é script do direnv, não arquivo de variáveis; os outros só parecem.
        for nao in [".envrc", ".environment", "env", "env.ts", ".env-backup.zip", "notas.txt"] {
            assert!(!is_env_name(nao), "{nao}");
        }
    }

    #[test]
    fn lists_reads_and_writes_only_env_files_inside_the_repo() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("repo");
        std::fs::create_dir_all(repo.join("apps/api")).unwrap();
        std::fs::create_dir_all(repo.join("node_modules/x")).unwrap();
        std::fs::write(repo.join(".env"), "A=1\r\nB=2\r\n").unwrap();
        std::fs::write(repo.join("apps/api/.env.local"), "C=3\n").unwrap();
        std::fs::write(repo.join("node_modules/x/.env"), "LIXO=1\n").unwrap();
        std::fs::write(repo.join("segredo.txt"), "nao e env").unwrap();
        std::fs::write(dir.path().join(".env"), "FORA=1\n").unwrap();

        // Lista: raiz primeiro, `node_modules` de fora.
        let nomes: Vec<String> = list(&repo).unwrap().into_iter().map(|f| f.path).collect();
        assert_eq!(nomes, vec![".env", "apps/api/.env.local"]);

        // Lê com o fim de linha normalizado.
        let c = read(&repo, ".env").unwrap();
        assert_eq!(c.text, "A=1\nB=2\n");

        // Grava e MANTÉM o CRLF que o arquivo usava.
        let novo = write(&repo, ".env", "A=1\nB=9\n", c.modified_ms).unwrap();
        assert_eq!(std::fs::read(repo.join(".env")).unwrap(), b"A=1\r\nB=9\r\n");
        assert_eq!(novo.text, "A=1\nB=9\n");
        // Sem temporário esquecido.
        assert!(!repo.join(".env.tandem-tmp").exists());

        // Edição concorrente: a modificação esperada não bate mais, então recusa.
        let e = write(&repo, ".env", "A=0\n", c.modified_ms - 5_000).unwrap_err().to_string();
        assert!(e.contains("mudou no disco"), "{e}");

        // Fora do repositório, com `..` ou caminho absoluto: recusa.
        assert!(read(&repo, "../.env").is_err());
        assert!(read(&repo, &dir.path().join(".env").to_string_lossy()).is_err());
        assert!(write(&repo, "../.env", "X=1\n", 0).is_err());
        // Arquivo que não é `.env`: recusa, mesmo dentro do repositório.
        assert!(read(&repo, "segredo.txt").is_err());
        assert!(write(&repo, "segredo.txt", "x", 0).is_err());
        // O erro cita o caminho, nunca o conteúdo.
        let e = read(&repo, "segredo.txt").unwrap_err().to_string();
        assert!(e.contains("segredo.txt") && !e.contains("nao e env"), "{e}");
    }
}
