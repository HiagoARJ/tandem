//! Comandos da tela "Contas": listar (status + limites), adicionar, editar, remover,
//! regras de pasta, overrides por projeto, login e status oficial.
//!
//! Toda alteração de configuração passa por `state::mutate_config` (salva, emite
//! `config-changed` e refaz o watcher). A pasta `~/.claude-<id>` nunca é apagada.

use crate::error::{fail, CmdResult};
use crate::state::{self, blocking, events, lock};
use anyhow::{bail, Context};
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};
use std::sync::Mutex;
use tandem_core::accounts::{self, Identity};
use tandem_core::config::{config_path, Account, Config, Rule};
use tandem_core::metrics::limits::{self, Limits};
use tandem_core::{migrate, paths};
use tauri::{AppHandle, Emitter, Manager, Runtime};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
#[cfg(windows)]
const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;

/// Contas com login em andamento (evita abrir dois logins da mesma conta).
#[derive(Default)]
pub struct LoginsInProgress(pub Mutex<HashSet<String>>);

/// Uma conta como a UI precisa: configuração + status de login + limites do plano.
#[derive(Debug, Clone, Serialize)]
pub struct AccountView {
    pub id: String,
    pub name: String,
    pub color: String,
    /// Como está no `config.toml` (pode ter `~`).
    pub config_dir: String,
    /// Caminho expandido.
    pub dir: String,
    pub is_default: bool,
    pub default_model: Option<String>,
    pub dir_exists: bool,
    pub has_credentials: bool,
    /// Lida do `.claude.json` da conta (`oauthAccount`). `None` = não logado.
    pub identity: Option<Identity>,
    /// Prefixos de pasta atribuídos a esta conta.
    pub rules: Vec<String>,
    /// `cachedUsageUtilization` do `.claude.json` (5h, semanal, créditos...). `None` = sem dados.
    pub limits: Option<Limits>,
    pub login_in_progress: bool,
}

/// Configuração global (para a tela "Contas").
#[derive(Debug, Clone, Serialize)]
pub struct ConfigView {
    pub config_path: String,
    pub default_account: String,
    pub claude_path: Option<String>,
    /// `claude.exe` encontrado (ou o erro, em `claude_exe_error`).
    pub claude_exe: Option<String>,
    pub claude_exe_error: Option<String>,
    pub rules: Vec<Rule>,
    pub overrides: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AddAccountResult {
    pub account: AccountView,
    /// O que foi feito ao preparar a pasta (cópia de settings, credenciais importadas...).
    pub log: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LoginFinished {
    pub id: String,
    pub ok: bool,
    pub error: Option<String>,
}

fn view(cfg: &Config, a: &Account, logins: &HashSet<String>) -> AccountView {
    let st = accounts::status(a);
    AccountView {
        id: a.id.clone(),
        name: a.name.clone(),
        color: a.color.clone(),
        config_dir: a.config_dir.clone(),
        dir: st.dir.to_string_lossy().into_owned(),
        is_default: a.id == cfg.default_account,
        default_model: a.default_model.clone(),
        dir_exists: st.dir_exists,
        has_credentials: st.has_credentials,
        identity: st.identity,
        rules: cfg.rules.iter().filter(|r| r.account == a.id).map(|r| r.prefix.clone()).collect(),
        limits: limits::read(a),
        login_in_progress: logins.contains(&a.id),
    }
}

fn logins<R: Runtime>(app: &AppHandle<R>) -> HashSet<String> {
    app.try_state::<LoginsInProgress>().map(|l| lock(&l.0).clone()).unwrap_or_default()
}

fn check_color(c: &str) -> anyhow::Result<()> {
    let hex = c.strip_prefix('#').unwrap_or("");
    if !matches!(hex.len(), 3 | 4 | 6 | 8) || !hex.chars().all(|ch| ch.is_ascii_hexdigit()) {
        bail!("cor inválida: '{c}' (use #rrggbb)");
    }
    Ok(())
}

fn clean_prefixes(prefixes: &[String]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for p in prefixes.iter().map(|p| p.trim()).filter(|p| !p.is_empty()) {
        if !out.iter().any(|o| paths::norm(o) == paths::norm(p)) {
            out.push(p.to_string());
        }
    }
    out
}

/// Lista as contas com status de login e limites.
#[tauri::command(rename_all = "snake_case")]
pub async fn list_accounts<R: Runtime>(app: AppHandle<R>) -> CmdResult<Vec<AccountView>> {
    blocking(move || {
        let cfg = state::config(&app);
        let logins = logins(&app);
        Ok(cfg.accounts.iter().map(|a| view(&cfg, a, &logins)).collect())
    })
    .await
}

/// Configuração global: conta padrão, regras, overrides e o `claude.exe` em uso.
#[tauri::command(rename_all = "snake_case")]
pub async fn get_config<R: Runtime>(app: AppHandle<R>) -> CmdResult<ConfigView> {
    blocking(move || {
        let cfg = state::config(&app);
        let exe = accounts::claude_exe(&cfg);
        Ok(ConfigView {
            config_path: config_path().to_string_lossy().into_owned(),
            default_account: cfg.default_account.clone(),
            claude_path: cfg.claude_path.clone(),
            claude_exe: exe.as_ref().ok().map(|p| p.to_string_lossy().into_owned()),
            claude_exe_error: exe.err().map(|e| format!("{e:#}")),
            rules: cfg.rules.clone(),
            overrides: cfg.overrides.clone(),
        })
    })
    .await
}

/// Cria uma conta (pasta padrão `~/.claude-<id>`) e as regras de pasta dela.
/// `copy_shared`: copia da conta padrão settings, commands, skills, agents e CLAUDE.md
/// (só o que faltar). `install_plugins`: registra os marketplaces e roda
/// `claude plugin install` dos plugins habilitados nas settings da conta padrão — é
/// obrigatório, porque `installed_plugins.json` guarda caminhos absolutos e não dá para copiar.
/// Se existir `~/.claude/account-switch/profiles/<id>.json`, as credenciais são importadas
/// dele (sem login). O andamento sai no evento `migrate-progress` com `job = "add:<id>"`.
#[tauri::command(rename_all = "snake_case")]
pub async fn add_account<R: Runtime>(
    app: AppHandle<R>,
    id: String,
    name: Option<String>,
    color: Option<String>,
    prefixes: Option<Vec<String>>,
    dir: Option<String>,
    copy_shared: Option<bool>,
    install_plugins: Option<bool>,
) -> CmdResult<AddAccountResult> {
    blocking(move || {
        let id = id.trim().to_string();
        if let Some(c) = &color {
            check_color(c)?;
        }
        let name = name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
        let dir = dir.map(|d| d.trim().to_string()).filter(|d| !d.is_empty());
        let prefixes = clean_prefixes(&prefixes.unwrap_or_default());
        let acc = state::mutate_config(&app, |cfg| {
            let acc = cfg.add_account(&id, name.as_deref(), dir.as_deref(), color.as_deref())?.clone();
            for p in &prefixes {
                cfg.add_rule(p, &id)?;
            }
            Ok(acc)
        })?;
        let cfg = state::config(&app);
        let profile = paths::default_claude_dir().join("account-switch").join("profiles").join(format!("{id}.json"));
        let job = format!("add:{id}");
        let mut sink = crate::commands::sessions::progress_sink(app.clone(), job.clone());
        let log = prepare_account_dir(
            &cfg,
            &acc,
            copy_shared.unwrap_or(false),
            install_plugins.unwrap_or(false),
            Some(profile).filter(|p| p.is_file()),
            &mut sink,
        );
        crate::commands::sessions::emit_done(&app, &job, 0, log.is_ok());
        let log = log?;
        let _ = app.emit(events::SESSIONS_CHANGED, crate::watcher::SessionsChanged { accounts: vec![acc.id.clone()], paths: vec![] });
        Ok(AddAccountResult { account: view(&cfg, &acc, &logins(&app)), log })
    })
    .await
}

/// Prepara a pasta de uma conta nova: cria a pasta e, se pedido, copia da conta padrão a
/// configuração compartilhada, reinstala os plugins habilitados e importa credenciais de um
/// perfil do antigo `switch.cjs`.
/// Nunca copia histórico de projetos (isso é o "mover projeto"/`migrate`).
pub fn prepare_account_dir(
    cfg: &Config,
    acc: &Account,
    copy_shared: bool,
    install_plugins: bool,
    creds_profile: Option<std::path::PathBuf>,
    on: &mut dyn FnMut(migrate::Progress),
) -> anyhow::Result<Vec<String>> {
    let mut log = vec![];
    std::fs::create_dir_all(acc.dir()).with_context(|| format!("criando {}", acc.dir().display()))?;
    log.push(format!("pasta pronta: {}", acc.dir().display()));
    let creds_profile = creds_profile.filter(|_| !acc.is_default_location());
    let from = cfg.default_account().clone();
    if (copy_shared || install_plugins || creds_profile.is_some()) && from.id != acc.id {
        let opt = migrate::Options {
            copy_shared,
            creds_profile,
            exclude_commands: cfg.accounts.iter().map(|a| format!("{}.md", a.id)).collect(),
            install_plugins,
        };
        // Prefixo que não casa com nenhuma pasta: só a parte compartilhada/credenciais é copiada.
        let plan = migrate::plan(&from, acc, NO_PROJECTS_PREFIX, &opt)?;
        log.extend(migrate::apply_with(cfg, acc, &plan, &opt, on)?);
    }
    Ok(log)
}

const NO_PROJECTS_PREFIX: &str = r"\\?\Tandem\sem-projetos";

/// Edita uma conta. Campos ausentes não mudam. `default_model: ""` limpa o modelo.
/// `prefixes`, se enviado, **substitui** todas as regras de pasta da conta.
#[tauri::command(rename_all = "snake_case")]
pub async fn update_account<R: Runtime>(
    app: AppHandle<R>,
    id: String,
    name: Option<String>,
    color: Option<String>,
    default_model: Option<String>,
    prefixes: Option<Vec<String>>,
) -> CmdResult<AccountView> {
    blocking(move || {
        if let Some(c) = &color {
            check_color(c)?;
        }
        state::mutate_config(&app, |cfg| {
            let acc = cfg.accounts.iter_mut().find(|a| a.id == id).with_context(|| format!("conta '{id}' não existe"))?;
            if let Some(n) = name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()) {
                acc.name = n;
            }
            if let Some(c) = color {
                acc.color = c;
            }
            if let Some(m) = default_model {
                acc.default_model = Some(m.trim().to_string()).filter(|m| !m.is_empty());
            }
            if let Some(p) = prefixes {
                cfg.rules.retain(|r| r.account != id);
                for p in clean_prefixes(&p) {
                    cfg.add_rule(&p, &id)?;
                }
            }
            Ok(())
        })?;
        let cfg = state::config(&app);
        let acc = cfg.account(&id).context("conta sumiu")?;
        Ok(view(&cfg, acc, &logins(&app)))
    })
    .await
}

/// Remove a conta do app (regras e overrides dela também). A pasta é mantida.
#[tauri::command(rename_all = "snake_case")]
pub async fn remove_account<R: Runtime>(app: AppHandle<R>, id: String) -> CmdResult<()> {
    blocking(move || state::mutate_config(&app, |cfg| cfg.remove_account(&id))).await
}

/// Define a conta padrão (dona dos projetos sem regra).
#[tauri::command(rename_all = "snake_case")]
pub async fn set_default_account<R: Runtime>(app: AppHandle<R>, id: String) -> CmdResult<()> {
    blocking(move || {
        state::mutate_config(&app, |cfg| {
            if cfg.account(&id).is_none() {
                bail!("conta '{id}' não existe");
            }
            cfg.default_account = id;
            Ok(())
        })
    })
    .await
}

/// Pastas sob `prefix` passam a usar `account` (substitui regra igual existente).
#[tauri::command(rename_all = "snake_case")]
pub async fn add_rule<R: Runtime>(app: AppHandle<R>, prefix: String, account: String) -> CmdResult<()> {
    let prefix = prefix.trim().to_string();
    if prefix.is_empty() {
        return Err(fail("informe a pasta"));
    }
    blocking(move || state::mutate_config(&app, |cfg| cfg.add_rule(&prefix, &account))).await
}

/// Remove a regra deste prefixo (comparação sem diferenciar maiúsculas e `/`/`\`).
#[tauri::command(rename_all = "snake_case")]
pub async fn remove_rule<R: Runtime>(app: AppHandle<R>, prefix: String) -> CmdResult<()> {
    blocking(move || {
        state::mutate_config(&app, |cfg| {
            let before = cfg.rules.len();
            cfg.rules.retain(|r| paths::norm(&r.prefix) != paths::norm(&prefix));
            if before == cfg.rules.len() {
                bail!("regra não encontrada: {prefix}");
            }
            Ok(())
        })
    })
    .await
}

/// Override manual de um projeto (vence qualquer regra). `account: null` remove o override.
#[tauri::command(rename_all = "snake_case")]
pub async fn set_override<R: Runtime>(app: AppHandle<R>, project: String, account: Option<String>) -> CmdResult<()> {
    blocking(move || {
        state::mutate_config(&app, |cfg| {
            cfg.overrides.retain(|p, _| paths::norm(p) != paths::norm(&project));
            if let Some(a) = account {
                if cfg.account(&a).is_none() {
                    bail!("conta '{a}' não existe");
                }
                cfg.overrides.insert(project, a);
            }
            Ok(())
        })
    })
    .await
}

/// Abre o login (`claude auth login`) da conta numa janela de console própria, sem bloquear
/// a UI. Retorna na hora; o fim chega no evento `account-login-finished`.
#[tauri::command(rename_all = "snake_case")]
pub async fn login_account<R: Runtime>(app: AppHandle<R>, id: String) -> CmdResult<()> {
    let cfg = state::config(&app);
    let acc = cfg.account(&id).with_context(|| format!("conta '{id}' não existe"))?.clone();
    let inflight = app.state::<LoginsInProgress>();
    if !lock(&inflight.0).insert(id.clone()) {
        return Err(fail(format!("já há um login em andamento para '{id}'")));
    }
    let handle = app.clone();
    std::thread::Builder::new().name(format!("login-{id}")).spawn(move || {
        let res = run_login(&cfg, &acc);
        if let Some(l) = handle.try_state::<LoginsInProgress>() {
            lock(&l.0).remove(&acc.id);
        }
        let payload = LoginFinished { id: acc.id.clone(), ok: res.is_ok(), error: res.err().map(|e| format!("{e:#}")) };
        let _ = handle.emit(events::LOGIN_FINISHED, payload);
    })?;
    Ok(())
}

/// Mesmo que `tandem_core::accounts::login`, mas com console próprio (o app não tem console).
fn run_login(cfg: &Config, acc: &Account) -> anyhow::Result<()> {
    std::fs::create_dir_all(acc.dir())?;
    let mut c = accounts::claude_command(cfg, acc)?;
    c.args(["auth", "login"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(CREATE_NEW_CONSOLE);
    }
    let st = c.status()?;
    if !st.success() {
        bail!("login falhou ({st})");
    }
    Ok(())
}

/// Saída de `claude auth status --json` da conta (fonte oficial; inicia o CLI, sem consumir plano).
#[tauri::command(rename_all = "snake_case")]
pub async fn auth_status<R: Runtime>(app: AppHandle<R>, id: String) -> CmdResult<Value> {
    blocking(move || {
        let cfg = state::config(&app);
        let acc = cfg.account(&id).with_context(|| format!("conta '{id}' não existe"))?;
        let mut c = accounts::claude_command(&cfg, acc)?;
        c.args(["auth", "status", "--json"]);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            c.creation_flags(CREATE_NO_WINDOW);
        }
        let out = c.output()?;
        let text = String::from_utf8_lossy(&out.stdout);
        serde_json::from_str(text.trim()).with_context(|| format!("saída inesperada de auth status: {text}"))
    })
    .await
}

pub fn setup<R: Runtime>(app: &mut tauri::App<R>) -> anyhow::Result<()> {
    app.manage(LoginsInProgress::default());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prepare_copies_shared_but_no_history() {
        let tmp = tempfile::tempdir().unwrap();
        let (src, dst) = (tmp.path().join("src"), tmp.path().join("dst"));
        std::fs::create_dir_all(src.join("projects").join("c--proj")).unwrap();
        std::fs::write(src.join("projects").join("c--proj").join("s.jsonl"), "{}\n").unwrap();
        std::fs::create_dir_all(src.join("commands")).unwrap();
        std::fs::write(src.join("commands").join("util.md"), "x").unwrap();
        std::fs::write(src.join("commands").join("novo.md"), "x").unwrap();
        std::fs::write(src.join("settings.json"), "{}").unwrap();
        std::fs::write(src.join("history.jsonl"), r#"{"project":"C:\\proj","display":"oi"}"#).unwrap();

        let mut cfg = Config::default();
        cfg.accounts[0].config_dir = src.to_string_lossy().into();
        cfg.add_account("novo", None, Some(&dst.to_string_lossy()), None).unwrap();
        let acc = cfg.account("novo").unwrap().clone();
        let log = prepare_account_dir(&cfg, &acc, true, false, None, &mut |_| {}).unwrap();
        assert!(dst.join("settings.json").is_file(), "{log:?}");
        assert!(dst.join("commands").join("util.md").is_file());
        assert!(!dst.join("commands").join("novo.md").exists(), "comando com o id de uma conta não vai");
        assert!(!dst.join("projects").exists(), "não copia histórico: {log:?}");
        assert!(!dst.join("history.jsonl").exists() || std::fs::read_to_string(dst.join("history.jsonl")).unwrap().is_empty());
    }

    #[test]
    fn color_validation() {
        assert!(check_color("#a1b2c3").is_ok());
        assert!(check_color("red").is_err());
        assert!(check_color("#12345\" onload=").is_err());
    }
}

command_group!(
    list_accounts,
    get_config,
    add_account,
    update_account,
    remove_account,
    set_default_account,
    add_rule,
    remove_rule,
    set_override,
    login_account,
    auth_status,
);
