//! Configuração do app: `%APPDATA%\Tandem\config.toml`.
//! Lista de N contas, regras pasta -> conta e overrides por projeto.

use crate::paths::{self, expand_home, has_prefix, norm};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Account {
    pub id: String,
    pub name: String,
    /// Pasta do `CLAUDE_CONFIG_DIR`. Aceita `~`. A pasta `~/.claude` é a padrão do CLI.
    pub config_dir: String,
    #[serde(default = "default_color")]
    pub color: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_model: Option<String>,
}

fn default_color() -> String {
    "#3b82f6".into()
}

impl Account {
    pub fn dir(&self) -> PathBuf {
        expand_home(&self.config_dir)
    }

    /// `~/.claude` sem `CLAUDE_CONFIG_DIR`: o CLI usa `~/.claude.json` fora da pasta.
    pub fn is_default_location(&self) -> bool {
        paths::same_path(&self.dir(), &paths::default_claude_dir())
    }

    /// Arquivo de estado global (`.claude.json`) desta conta.
    pub fn global_json(&self) -> PathBuf {
        if self.is_default_location() {
            paths::home().join(".claude.json")
        } else {
            self.dir().join(".claude.json")
        }
    }

    /// Variável de ambiente a passar ao CLI. Na pasta padrão não se define nada,
    /// para não mudar o local do `.claude.json` nem o nome da credencial.
    pub fn env(&self) -> Option<(&'static str, String)> {
        if self.is_default_location() {
            None
        } else {
            Some(("CLAUDE_CONFIG_DIR", self.dir().to_string_lossy().into_owned()))
        }
    }

    pub fn projects_dir(&self) -> PathBuf {
        self.dir().join("projects")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Rule {
    pub prefix: String,
    pub account: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Alerts {
    /// Percentuais de limite (5h/semanal) que geram notificação.
    pub thresholds: Vec<u8>,
}

impl Default for Alerts {
    fn default() -> Self {
        Self { thresholds: vec![50, 75, 90] }
    }
}

/// Limite de consumo escolhido pelo usuário: ao chegar nele, o app PARA as conversas da conta
/// (diferente de [`Alerts`], que só avisa). Cada conta tem o seu, em [`Config::guards`].
///
/// Serve para não queimar o plano inteiro numa tarefa longa: o teto do plano é 100%, este é
/// um teto próprio, abaixo dele.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Guard {
    #[serde(default)]
    pub enabled: bool,
    /// Para quando a sessão de 5h chega a este percentual. `None` = não limita esta janela.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub five_hour: Option<u8>,
    /// Para quando a janela semanal chega a este percentual.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seven_day: Option<u8>,
}

impl Guard {
    /// Teto configurado para um tipo de janela, se o limite estiver ligado.
    pub fn threshold(&self, kind: &str) -> Option<u8> {
        if !self.enabled {
            return None;
        }
        match kind {
            "five_hour" => self.five_hour,
            "seven_day" => self.seven_day,
            _ => None,
        }
        .filter(|t| (1..=100).contains(t))
    }
}

/// Preferências visuais da interface (design system "liquid glass").
///
/// Ficam no `config.toml` em vez de só no `localStorage` porque o **backend** precisa delas
/// antes de a interface carregar: o efeito Mica/Acrylic da janela é aplicado no `setup` do
/// Tauri, e para isso é preciso saber se o tema escolhido é claro ou escuro (senão a janela
/// pisca na cor errada no primeiro quadro). A interface também guarda uma cópia no
/// `localStorage`, que serve só para pintar o primeiro quadro sem esperar o IPC.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UiPrefs {
    /// Id do tema: `aurora` (padrão), `tahoe`, `sunset`, `ocean`, `forest` ou `mono`.
    /// Valor desconhecido cai no padrão na interface; aqui a gente só guarda o texto.
    #[serde(default = "default_theme")]
    pub theme: String,
    /// Nível de efeitos: `full`, `subtle` ou `off` ("off" = sem vidro e sem animação).
    #[serde(default = "default_effects")]
    pub effects: String,
}

fn default_theme() -> String {
    "aurora".into()
}

fn default_effects() -> String {
    "full".into()
}

impl Default for UiPrefs {
    fn default() -> Self {
        Self { theme: default_theme(), effects: default_effects() }
    }
}

impl UiPrefs {
    /// O tema escolhido é escuro? `tahoe` segue o sistema, então depende de `system_dark`.
    /// É o que decide a cor do Mica e do modo escuro imersivo da moldura do Windows.
    pub fn is_dark(&self, system_dark: bool) -> bool {
        match self.theme.as_str() {
            "tahoe" => system_dark,
            t if LIGHT_THEMES.contains(&t) => false,
            // Os outros são escuros. Tema desconhecido cai no padrão (aurora, escuro).
            _ => true,
        }
    }

    /// O nível de efeitos pede vidro de verdade na janela? Em `off` a janela fica opaca.
    pub fn wants_backdrop(&self) -> bool {
        self.effects != "off"
    }
}

/// Temas claros fixos (os `light: true` de `ui/src/stores/theme.ts`): a janela usa o Mica claro.
pub const LIGHT_THEMES: &[&str] =
    &["liquid", "bento", "brutal", "papel", "holo", "argila", "musgo", "gelo", "memphis", "relevo", "mesh", "sakura", "suico"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Config {
    pub default_account: String,
    /// Caminho do `claude.exe`. Vazio = procurar no PATH e em `~/.local/bin`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub claude_path: Option<String>,
    #[serde(default)]
    pub accounts: Vec<Account>,
    #[serde(default)]
    pub rules: Vec<Rule>,
    /// Projeto (caminho) -> id da conta. Vence qualquer regra.
    #[serde(default)]
    pub overrides: BTreeMap<String, String>,
    /// Pastas abertas à mão pelo botão "Abrir pasta". Aparecem na sidebar mesmo sem conversa
    /// ainda, e voltam na próxima abertura do app. A conta de cada uma sai de `account_for`.
    #[serde(default)]
    pub folders: Vec<String>,
    #[serde(default)]
    pub alerts: Alerts,
    /// Limite de consumo que PARA as conversas, POR CONTA (id da conta -> [`Guard`]). Cada
    /// conta tem plano e folga próprios, então um teto único para todas não serviria: 80% da
    /// corporativa e 80% da pessoal são decisões diferentes.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub guards: BTreeMap<String, Guard>,
    /// Tema e nível de efeitos da interface (ver [`UiPrefs`]).
    #[serde(default)]
    pub ui: UiPrefs,
    /// Idioma em que o Claude deve raciocinar e descrever o que faz (ver [`Config::language_prompt`]).
    /// Vazio = não pedir nada, e o modelo escolhe (costuma pensar em inglês).
    #[serde(default = "default_language")]
    pub language: String,
    /// No modo bypass o CLI ainda pede confirmação em alguns casos (verificações de segurança
    /// dele). Ligado, o app aprova esses pedidos sozinho, sem mostrar o cartão. Perguntas do
    /// Claude e revisão de plano continuam aparecendo. Desligado por padrão.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bypass_auto_approve: bool,
}

fn default_language() -> String {
    "português do Brasil".into()
}

impl Default for Config {
    fn default() -> Self {
        Self {
            default_account: "pessoal".into(),
            language: default_language(),
            claude_path: None,
            accounts: vec![Account {
                id: "pessoal".into(),
                name: "Pessoal".into(),
                config_dir: "~/.claude".into(),
                color: default_color(),
                default_model: None,
            }],
            rules: vec![],
            overrides: BTreeMap::new(),
            folders: vec![],
            alerts: Alerts::default(),
            guards: BTreeMap::new(),
            ui: UiPrefs::default(),
            bypass_auto_approve: false,
        }
    }
}

/// Pasta de dados do app (`%APPDATA%\Tandem`). `TANDEM_HOME` sobrescreve (testes).
/// Na primeira execução depois de uma troca de nome, herda a pasta antiga ([`LEGACY_DIRS`]).
pub fn app_dir() -> PathBuf {
    if let Ok(p) = std::env::var("TANDEM_HOME") {
        return PathBuf::from(p);
    }
    app_dir_in(&dirs::config_dir().unwrap_or_else(paths::home))
}

/// Nomes que o app já teve, do mais novo para o mais velho, e se a pasta antiga é MOVIDA.
///
/// `Relay` é copiada e fica onde está: o app com o nome antigo pode continuar instalado ao lado
/// do Tandem, e movê-la o deixaria sem configuração. `ClaudeDuo` é de antes dos instaladores e
/// segue sendo movida, como sempre foi.
const LEGACY_DIRS: &[(&str, bool)] = &[("Relay", false), ("ClaudeDuo", true)];

/// A pasta de dados dentro de `base`, herdando a de um nome antigo na primeira execução.
fn app_dir_in(base: &Path) -> PathBuf {
    let dir = base.join("Tandem");
    if !dir.exists() {
        if let Some((legacy, mover)) = LEGACY_DIRS.iter().map(|(n, m)| (base.join(n), *m)).find(|(p, _)| p.is_dir()) {
            if let Err(e) = adopt_legacy_dir(&legacy, &dir, mover) {
                eprintln!("aviso: não deu para herdar {}: {e}", legacy.display());
                return legacy;
            }
        }
    }
    dir
}

/// Traz a pasta antiga para a nova. Com `mover`, tenta o `rename`; sem ele, ou se o `rename`
/// falhar (ex.: volumes diferentes), copia os arquivos e deixa a original intacta como backup.
fn adopt_legacy_dir(legacy: &Path, dir: &Path, mover: bool) -> std::io::Result<()> {
    if mover && std::fs::rename(legacy, dir).is_ok() {
        return Ok(());
    }
    std::fs::create_dir_all(dir)?;
    for e in std::fs::read_dir(legacy)?.flatten() {
        if e.file_type().is_ok_and(|t| t.is_file()) {
            let dst = dir.join(e.file_name());
            if !dst.exists() {
                std::fs::copy(e.path(), dst)?;
            }
        }
    }
    Ok(())
}

pub fn config_path() -> PathBuf {
    app_dir().join("config.toml")
}

impl Config {
    /// Limite de consumo da conta `id` (desligado, se ela não tem um).
    pub fn guard_of(&self, id: &str) -> Guard {
        self.guards.get(id).cloned().unwrap_or_default()
    }

    /// Instrução acrescentada ao prompt de sistema do CLI (`--append-system-prompt`).
    ///
    /// Sem ela a resposta já sai no idioma do usuário, mas o raciocínio (os blocos
    /// "Pensamento") e a descrição das chamadas de ferramenta saem em inglês, e são
    /// justamente o que a tela mostra enquanto o Claude trabalha.
    pub fn language_prompt(&self) -> Option<String> {
        let l = self.language.trim();
        (!l.is_empty()).then(|| {
            format!(
                "Escreva em {l} tudo o que o usuário lê: as respostas, o seu raciocínio (thinking) e o campo                  `description` das chamadas de ferramenta. Código, comandos, nomes de arquivo e identificadores                  ficam como estão."
            )
        })
    }

    /// Carrega o arquivo ou devolve a configuração inicial (só a conta pessoal).
    pub fn load_or_default() -> Result<Self> {
        let p = config_path();
        if p.exists() {
            Self::load(&p)
        } else {
            Ok(Self::default())
        }
    }

    pub fn load(path: &Path) -> Result<Self> {
        let s = std::fs::read_to_string(path).with_context(|| format!("lendo {}", path.display()))?;
        let cfg: Config = toml::from_str(&s).with_context(|| format!("config inválida: {}", path.display()))?;
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn save(&self) -> Result<()> {
        self.save_to(&config_path())
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        self.validate()?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, toml::to_string_pretty(self)?)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }

    pub fn validate(&self) -> Result<()> {
        if self.account(&self.default_account).is_none() {
            bail!("conta padrão '{}' não existe", self.default_account);
        }
        let mut seen = std::collections::HashSet::new();
        for a in &self.accounts {
            if a.id.is_empty() || !a.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
                bail!("id de conta inválido: '{}' (use letras, números, - ou _)", a.id);
            }
            if !seen.insert(a.id.clone()) {
                bail!("conta duplicada: {}", a.id);
            }
        }
        let mut dirs = std::collections::HashSet::new();
        for a in &self.accounts {
            if !dirs.insert(norm(&a.dir().to_string_lossy())) {
                bail!("duas contas usam a mesma pasta: {}", a.dir().display());
            }
        }
        for r in self.rules.iter().map(|r| &r.account).chain(self.overrides.values()) {
            if self.account(r).is_none() {
                bail!("regra aponta para conta inexistente: {r}");
            }
        }
        Ok(())
    }

    pub fn account(&self, id: &str) -> Option<&Account> {
        self.accounts.iter().find(|a| a.id == id)
    }

    pub fn default_account(&self) -> &Account {
        self.account(&self.default_account).expect("validado")
    }

    /// Conta dona de uma pasta: override > regra de prefixo mais longo > conta padrão.
    pub fn account_for(&self, cwd: &str) -> &Account {
        if let Some(id) = self.overrides.iter().find(|(p, _)| norm(p) == norm(cwd)).map(|(_, id)| id) {
            if let Some(a) = self.account(id) {
                return a;
            }
        }
        self.rules
            .iter()
            .filter(|r| has_prefix(cwd, &r.prefix))
            .max_by_key(|r| norm(&r.prefix).len())
            .and_then(|r| self.account(&r.account))
            .unwrap_or_else(|| self.default_account())
    }

    /// Por que a pasta caiu nessa conta: `override`, `rule:<prefixo>` ou `default`.
    /// Serve para a UI explicar a sugestão ao abrir uma pasta nova.
    pub fn account_reason(&self, cwd: &str) -> String {
        if self.overrides.iter().any(|(p, id)| norm(p) == norm(cwd) && self.account(id).is_some()) {
            return "override".into();
        }
        match self
            .rules
            .iter()
            .filter(|r| has_prefix(cwd, &r.prefix))
            .max_by_key(|r| norm(&r.prefix).len())
            .filter(|r| self.account(&r.account).is_some())
        {
            Some(r) => format!("rule:{}", r.prefix),
            None => "default".into(),
        }
    }

    /// Adiciona conta nova. A pasta padrão é `~/.claude-<id>`.
    pub fn add_account(&mut self, id: &str, name: Option<&str>, dir: Option<&str>, color: Option<&str>) -> Result<&Account> {
        if self.account(id).is_some() {
            bail!("conta '{id}' já existe");
        }
        self.accounts.push(Account {
            id: id.into(),
            name: name.unwrap_or(id).into(),
            config_dir: dir.map(String::from).unwrap_or_else(|| format!("~/.claude-{id}")),
            color: color.map(String::from).unwrap_or_else(|| pick_color(self.accounts.len())),
            default_model: None,
        });
        if let Err(e) = self.validate() {
            self.accounts.pop();
            return Err(e);
        }
        Ok(self.accounts.last().unwrap())
    }

    pub fn remove_account(&mut self, id: &str) -> Result<()> {
        if id == self.default_account {
            bail!("não dá para remover a conta padrão");
        }
        let before = self.accounts.len();
        self.accounts.retain(|a| a.id != id);
        if before == self.accounts.len() {
            bail!("conta '{id}' não existe");
        }
        self.rules.retain(|r| r.account != id);
        self.overrides.retain(|_, a| a != id);
        Ok(())
    }

    /// Guarda uma pasta aberta à mão (idempotente). Devolve `true` se ela ainda não estava lá.
    pub fn add_folder(&mut self, path: &str) -> bool {
        let path = path.trim().trim_end_matches(['\\', '/']);
        if path.is_empty() || self.folders.iter().any(|f| norm(f) == norm(path)) {
            return false;
        }
        self.folders.push(path.to_string());
        self.folders.sort_by_key(|f| norm(f));
        true
    }

    /// Tira a pasta da lista de abertas à mão (as conversas dela continuam onde estão).
    pub fn remove_folder(&mut self, path: &str) -> bool {
        let before = self.folders.len();
        self.folders.retain(|f| norm(f) != norm(path));
        before != self.folders.len()
    }

    /// Essa pasta foi aberta à mão?
    pub fn has_folder(&self, path: &str) -> bool {
        self.folders.iter().any(|f| norm(f) == norm(path))
    }

    pub fn add_rule(&mut self, prefix: &str, account: &str) -> Result<()> {
        if self.account(account).is_none() {
            bail!("conta '{account}' não existe");
        }
        self.rules.retain(|r| norm(&r.prefix) != norm(prefix));
        self.rules.push(Rule { prefix: prefix.into(), account: account.into() });
        Ok(())
    }
}

fn pick_color(i: usize) -> String {
    const PALETTE: [&str; 8] = ["#3b82f6", "#f97316", "#10b981", "#a855f7", "#ef4444", "#eab308", "#06b6d4", "#ec4899"];
    PALETTE[i % PALETTE.len()].into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> Config {
        let mut c = Config::default();
        c.add_account("trabalho", Some("Trabalho"), None, None).unwrap();
        c.add_account("cliente", None, None, None).unwrap();
        c.add_rule(r"C:\Users\Dev\Desktop\Trabalho", "trabalho").unwrap();
        c.add_rule(r"C:\Users\Dev\Desktop\Trabalho\Cliente", "cliente").unwrap();
        c
    }

    #[test]
    fn routing() {
        let mut c = cfg();
        assert_eq!(c.account_for(r"c:\users\dev\desktop\trabalho\portal").id, "trabalho");
        assert_eq!(c.account_for(r"C:\Users\Dev\Desktop\Trabalho\Cliente\x").id, "cliente");
        assert_eq!(c.account_for(r"C:\Users\Dev\Downloads").id, "pessoal");
        c.overrides.insert(r"C:\Users\Dev\Desktop\Trabalho\Portal".into(), "pessoal".into());
        assert_eq!(c.account_for(r"C:\Users\Dev\Desktop\Trabalho\Portal").id, "pessoal");
    }

    #[test]
    fn reason_explains_the_pick() {
        let mut c = cfg();
        assert_eq!(c.account_reason(r"C:\Users\Dev\Downloads"), "default");
        assert_eq!(c.account_reason(r"C:\Users\Dev\Desktop\Trabalho\Portal"), format!(r"rule:C:\Users\Dev\Desktop\Trabalho"));
        // O prefixo mais longo vence também na explicação.
        assert_eq!(c.account_reason(r"C:\Users\Dev\Desktop\Trabalho\Cliente\x"), format!(r"rule:C:\Users\Dev\Desktop\Trabalho\Cliente"));
        c.overrides.insert(r"C:\Users\Dev\Desktop\Trabalho\Portal".into(), "pessoal".into());
        assert_eq!(c.account_reason(r"c:/users/dev/desktop/trabalho/portal"), "override");
    }

    #[test]
    fn manual_folders_are_unique_and_persist() {
        let mut c = cfg();
        assert!(c.add_folder(r"C:\Users\Dev\Projetos\App\"));
        // Mesma pasta com outra grafia (barra final, `/`, maiúsculas) não entra duas vezes.
        assert!(!c.add_folder(r"c:/users/dev/projetos/app"));
        assert_eq!(c.folders, vec![r"C:\Users\Dev\Projetos\App".to_string()]);
        assert!(c.has_folder(r"C:\Users\Dev\Projetos\app"));
        assert!(!c.add_folder("   "));

        // Sobrevive ao round-trip do TOML.
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("config.toml");
        c.save_to(&p).unwrap();
        assert_eq!(Config::load(&p).unwrap().folders, c.folders);

        assert!(c.remove_folder(r"C:/Users/Dev/Projetos/App"));
        assert!(!c.remove_folder(r"C:\Users\Dev\Projetos\App"));
        assert!(c.folders.is_empty());
    }

    #[test]
    fn env_only_for_non_default() {
        let c = cfg();
        assert!(c.account("pessoal").unwrap().env().is_none());
        let (k, v) = c.account("trabalho").unwrap().env().unwrap();
        assert_eq!(k, "CLAUDE_CONFIG_DIR");
        assert!(v.ends_with(".claude-trabalho"));
        assert!(c.account("trabalho").unwrap().global_json().ends_with(".claude-trabalho/.claude.json"));
    }

    #[test]
    fn roundtrip_and_validation() {
        let c = cfg();
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("config.toml");
        c.save_to(&p).unwrap();
        assert_eq!(Config::load(&p).unwrap(), c);
        let mut bad = c.clone();
        assert!(bad.add_account("trabalho", None, None, None).is_err());
        assert!(bad.add_account("x", None, Some("~/.claude-trabalho"), None).is_err());
        assert!(bad.remove_account("pessoal").is_err());
        bad.remove_account("cliente").unwrap();
        assert!(bad.rules.iter().all(|r| r.account != "cliente"));
    }

    /// Preferências visuais: default, round-trip no TOML e config antiga (sem a seção `[ui]`).
    #[test]
    fn ui_prefs_roundtrip_and_backward_compat() {
        let mut c = cfg();
        assert_eq!(c.ui, UiPrefs { theme: "aurora".into(), effects: "full".into() });
        // Aurora é escuro nos dois casos; tahoe acompanha o sistema.
        assert!(c.ui.is_dark(false) && c.ui.is_dark(true));
        c.ui.theme = "tahoe".into();
        assert!(!c.ui.is_dark(false) && c.ui.is_dark(true));
        assert!(c.ui.wants_backdrop());
        c.ui.effects = "off".into();
        assert!(!c.ui.wants_backdrop());

        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("config.toml");
        c.save_to(&p).unwrap();
        assert_eq!(Config::load(&p).unwrap().ui, c.ui);

        // Config gravada antes do design system (sem `[ui]`) continua carregando com o padrão.
        let legacy = dir.path().join("legacy.toml");
        std::fs::write(
            &legacy,
            "default_account = \"pessoal\"

[[accounts]]
id = \"pessoal\"
name = \"Pessoal\"
config_dir = \"~/.claude\"
",
        )
        .unwrap();
        assert_eq!(Config::load(&legacy).unwrap().ui, UiPrefs::default());
    }

    /// Herança da pasta antiga (`ClaudeDuo` -> `Tandem`) depois do rename do app.
    #[test]
    fn adopts_legacy_app_dir() {
        let base = tempfile::tempdir().unwrap();
        let (legacy, dir) = (base.path().join("ClaudeDuo"), base.path().join("Tandem"));
        std::fs::create_dir_all(&legacy).unwrap();
        std::fs::write(legacy.join("config.toml"), "default_account = \"pessoal\"\n").unwrap();
        std::fs::write(legacy.join("state.db"), "x").unwrap();

        adopt_legacy_dir(&legacy, &dir, true).unwrap();
        assert!(dir.join("config.toml").is_file() && dir.join("state.db").is_file());
        assert!(std::fs::read_to_string(dir.join("config.toml")).unwrap().contains("pessoal"));

        // Com o destino já existente, não sobrescreve o que estiver lá.
        let base2 = tempfile::tempdir().unwrap();
        let (legacy2, dir2) = (base2.path().join("ClaudeDuo"), base2.path().join("Tandem"));
        std::fs::create_dir_all(&legacy2).unwrap();
        std::fs::create_dir_all(&dir2).unwrap();
        std::fs::write(legacy2.join("config.toml"), "antigo").unwrap();
        std::fs::write(dir2.join("config.toml"), "novo").unwrap();
        adopt_legacy_dir(&legacy2, &dir2, true).unwrap();
        assert_eq!(std::fs::read_to_string(dir2.join("config.toml")).unwrap(), "novo");
    }

    /// `Relay` -> `Tandem`: a pasta do nome anterior é COPIADA (o app antigo pode continuar
    /// instalado) e ganha da `ClaudeDuo`, que é mais velha.
    #[test]
    fn inherits_relay_dir_by_copy() {
        let base = tempfile::tempdir().unwrap();
        for (nome, conta) in [("Relay", "do-relay"), ("ClaudeDuo", "do-duo")] {
            std::fs::create_dir_all(base.path().join(nome)).unwrap();
            std::fs::write(base.path().join(nome).join("config.toml"), format!("default_account = \"{conta}\"\n")).unwrap();
        }
        let dir = app_dir_in(base.path());
        assert_eq!(dir, base.path().join("Tandem"));
        assert!(std::fs::read_to_string(dir.join("config.toml")).unwrap().contains("do-relay"));
        assert!(base.path().join("Relay").join("config.toml").is_file(), "a pasta do Relay fica como estava");

        // Segunda execução: a pasta nova já existe e não é sobrescrita.
        std::fs::write(dir.join("config.toml"), "mudou").unwrap();
        assert_eq!(std::fs::read_to_string(app_dir_in(base.path()).join("config.toml")).unwrap(), "mudou");
    }
}
