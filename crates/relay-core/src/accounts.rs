//! Estado de cada conta: quem está logado, pasta pronta, binário do CLI e login.

use crate::config::{Account, Config};
use crate::paths;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Identity {
    pub email: Option<String>,
    pub organization: Option<String>,
    pub account_uuid: Option<String>,
    pub organization_uuid: Option<String>,
}

impl Identity {
    pub fn key(&self) -> Option<String> {
        Some(format!("{}|{}", self.account_uuid.as_ref()?, self.organization_uuid.as_deref().unwrap_or("")))
    }
    pub fn label(&self) -> String {
        match (&self.email, &self.organization) {
            (Some(e), Some(o)) => format!("{e} ({o})"),
            (Some(e), None) => e.clone(),
            _ => "não logado".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountStatus {
    pub id: String,
    pub name: String,
    pub color: String,
    pub dir: PathBuf,
    pub dir_exists: bool,
    pub has_credentials: bool,
    pub identity: Option<Identity>,
}

pub fn read_json(path: &Path) -> Result<Value> {
    let s = std::fs::read_to_string(path).with_context(|| format!("lendo {}", path.display()))?;
    Ok(serde_json::from_str(&s).with_context(|| format!("JSON inválido: {}", path.display()))?)
}

pub fn write_json_atomic(path: &Path, v: &Value) -> Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = path.with_extension("json.duo-tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(v)?)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

pub fn identity_from_oauth(v: &Value) -> Option<Identity> {
    let o = v.get("oauthAccount")?;
    if o.is_null() {
        return None;
    }
    let s = |k: &str| o.get(k).and_then(Value::as_str).map(String::from);
    Some(Identity {
        email: s("emailAddress"),
        organization: s("organizationName"),
        account_uuid: s("accountUuid"),
        organization_uuid: s("organizationUuid"),
    })
}

/// Leitura rápida, sem iniciar o CLI.
pub fn status(acc: &Account) -> AccountStatus {
    let dir = acc.dir();
    let identity = read_json(&acc.global_json()).ok().as_ref().and_then(identity_from_oauth);
    AccountStatus {
        id: acc.id.clone(),
        name: acc.name.clone(),
        color: acc.color.clone(),
        dir_exists: dir.is_dir(),
        has_credentials: dir.join(".credentials.json").is_file(),
        dir,
        identity,
    }
}

/// Localiza o `claude.exe`: config > PATH > `~/.local/bin`.
pub fn claude_exe(cfg: &Config) -> Result<PathBuf> {
    if let Some(p) = &cfg.claude_path {
        let p = paths::expand_home(p);
        if p.is_file() {
            return Ok(p);
        }
        bail!("claude_path configurado não existe: {}", p.display());
    }
    let names: &[&str] = if cfg!(windows) { &["claude.exe", "claude.cmd"] } else { &["claude"] };
    if let Some(path) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path) {
            for n in names {
                let c = dir.join(n);
                if c.is_file() {
                    return Ok(c);
                }
            }
        }
    }
    let local = paths::home().join(".local").join("bin").join(names[0]);
    if local.is_file() {
        return Ok(local);
    }
    bail!("claude.exe não encontrado. Defina claude_path em {}", crate::config::config_path().display())
}

/// Monta um `Command` do CLI já apontado para a conta.
pub fn claude_command(cfg: &Config, acc: &Account) -> Result<Command> {
    let mut c = Command::new(claude_exe(cfg)?);
    match acc.env() {
        Some((k, v)) => {
            c.env(k, v);
        }
        None => {
            c.env_remove("CLAUDE_CONFIG_DIR");
        }
    }
    Ok(c)
}

/// Resultado de `claude auth status --json` para a conta (fonte oficial).
pub fn auth_status(cfg: &Config, acc: &Account) -> Result<Value> {
    let out = claude_command(cfg, acc)?.args(["auth", "status", "--json"]).output()?;
    let text = String::from_utf8_lossy(&out.stdout);
    serde_json::from_str(text.trim()).with_context(|| format!("saída inesperada de auth status: {text}"))
}

/// Login interativo (abre o navegador). Bloqueia até terminar.
pub fn login(cfg: &Config, acc: &Account) -> Result<()> {
    std::fs::create_dir_all(acc.dir())?;
    let st = claude_command(cfg, acc)?.args(["auth", "login"]).status()?;
    if !st.success() {
        bail!("login falhou ({st})");
    }
    Ok(())
}

/// Importa credenciais de um perfil salvo pelo antigo `switch.cjs` (`{creds, account}`),
/// sem sobrescrever o que já existir no destino.
pub fn import_switch_profile(acc: &Account, profile: &Path) -> Result<Vec<String>> {
    let mut done = vec![];
    let p = read_json(profile)?;
    let (Some(creds), Some(account)) = (p.get("creds"), p.get("account")) else {
        bail!("perfil sem 'creds'/'account': {}", profile.display());
    };
    if acc.is_default_location() {
        bail!("importar perfil na pasta padrão não é suportado (use uma conta com pasta própria)");
    }
    std::fs::create_dir_all(acc.dir())?;
    let cred_file = acc.dir().join(".credentials.json");
    if !cred_file.exists() {
        write_json_atomic(&cred_file, creds)?;
        done.push(format!("credenciais -> {}", cred_file.display()));
    }
    let gj = acc.global_json();
    let mut g = if gj.exists() { read_json(&gj)? } else { Value::Object(Default::default()) };
    let obj = g.as_object_mut().context(".claude.json não é objeto")?;
    if obj.get("oauthAccount").map_or(true, Value::is_null) {
        obj.insert("oauthAccount".into(), account.clone());
        write_json_atomic(&gj, &g)?;
        done.push(format!("oauthAccount -> {}", gj.display()));
    }
    Ok(done)
}
