//! Utilitários de caminho. No Windows a comparação ignora maiúsculas e trata `/` e `\` como iguais.

use std::path::{Path, PathBuf};

/// Pasta padrão do Claude Code (`~/.claude`).
pub fn default_claude_dir() -> PathBuf {
    home().join(".claude")
}

pub fn home() -> PathBuf {
    dirs::home_dir().expect("pasta do usuário não encontrada")
}

/// Expande `~` no início do caminho.
pub fn expand_home(s: &str) -> PathBuf {
    if let Some(rest) = s.strip_prefix("~") {
        let rest = rest.trim_start_matches(['/', '\\']);
        if rest.is_empty() {
            return home();
        }
        return home().join(rest);
    }
    PathBuf::from(s)
}

/// Forma canônica para comparação: separador `\`, sem barra final e minúsculas no Windows.
pub fn norm(p: &str) -> String {
    let mut s = p.replace('/', "\\");
    while s.len() > 3 && s.ends_with('\\') {
        s.pop();
    }
    if cfg!(windows) {
        s = s.to_lowercase();
    }
    s
}

pub fn same_path(a: &Path, b: &Path) -> bool {
    norm(&a.to_string_lossy()) == norm(&b.to_string_lossy())
}

/// `path` é igual a `prefix` ou está dentro dele.
pub fn has_prefix(path: &str, prefix: &str) -> bool {
    let (p, pre) = (norm(path), norm(prefix));
    p == pre || p.starts_with(&format!("{pre}\\"))
}

/// Codificação que o Claude Code usa para o nome da pasta em `projects/`: todo caractere
/// não alfanumérico vira `-`. Usada só como fallback, pois a fonte confiável é o campo `cwd`.
pub fn encode_project_dir(cwd: &str) -> String {
    cwd.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

/// O nome da pasta de projeto corresponde ao prefixo codificado (fallback sem `cwd`).
pub fn dir_name_matches_prefix(dir_name: &str, prefix: &str) -> bool {
    let (d, e) = (dir_name.to_lowercase(), encode_project_dir(prefix).to_lowercase());
    let e = e.trim_end_matches('-').to_string();
    d == e || d.starts_with(&format!("{e}-"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefix_rules() {
        assert!(has_prefix(r"C:\Users\Dev\Desktop\Trabalho\Portal", r"c:/users/dev/desktop/trabalho"));
        assert!(has_prefix(r"C:\Users\Dev\Desktop\Trabalho", r"C:\Users\Dev\Desktop\Trabalho\"));
        assert!(!has_prefix(r"C:\Users\Dev\Desktop\Trabalho2", r"C:\Users\Dev\Desktop\Trabalho"));
    }

    #[test]
    fn encoded_dirs() {
        assert_eq!(encode_project_dir(r"C:\Users\Dev\Desktop\Trabalho\Portal Api"), "C--Users-Dev-Desktop-Trabalho-Portal-Api");
        assert!(dir_name_matches_prefix("c--Users-Dev-Desktop-Trabalho-Portal", r"C:\Users\Dev\Desktop\Trabalho"));
        assert!(!dir_name_matches_prefix("c--Users-Dev-Desktop-Trabalho2", r"C:\Users\Dev\Desktop\Trabalho"));
    }
}
