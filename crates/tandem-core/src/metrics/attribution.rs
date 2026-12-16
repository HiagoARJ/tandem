//! **Quem realmente rodou cada chamada.**
//!
//! Antes, o uso era atribuído pela pasta do projeto (`cwd` → regra da conta). Isso dava dois
//! problemas: a mesma conversa copiada em duas pastas de conta contava duas vezes (ou era
//! descartada, escondendo uso real), e mudar uma regra reescrevia o passado.
//!
//! As transcrições do Claude Code têm a resposta de verdade:
//!
//! | Linha | O que diz | Confiança |
//! |---|---|---|
//! | `{"type":"session-owner","accountUuid":…,"organizationUuid":…}` | a conta que rodou a conversa | **declarada** |
//! | `{"type":"attachment","attachment":{"type":"credential_org","organizationUuid":…}}` | a organização mudou no meio da conversa | **declarada** (fronteira) |
//! | nada | histórico antigo: só sobra a regra de pasta | **estimada** |
//!
//! As duas primeiras aparecem **antes** dos eventos que valem (verificado nas transcrições
//! reais: a cada turno o CLI regrava `session-owner`, e o `credential_org` vem no turno em que
//! a credencial trocou). Então basta varrer o arquivo em ordem com [`OwnerTracker`]: cada
//! evento recebe o dono em vigor naquele ponto.

use crate::accounts::{identity_from_oauth, read_json, Identity};
use crate::config::{Account, Config};
use crate::sessions::{quick_str, top_fields};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Por qual caminho o dono de um evento foi decidido.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Via {
    /// Linha `session-owner`: a conversa declara quem a rodou.
    Owner,
    /// Fronteira `credential_org`: a organização trocou no meio da conversa.
    Org,
    /// Plano emprestado: o Tandem subiu a conversa com a credencial de OUTRA conta. O CLI não
    /// registra isso na transcrição, então a fonte é o próprio app (`borrowed_plans`).
    Lent,
    /// Sem informação na transcrição: palpite pela regra de pasta (uso **estimado**).
    Folder,
}

impl Via {
    pub fn as_str(self) -> &'static str {
        match self {
            Via::Owner => "owner",
            Via::Org => "org",
            Via::Lent => "lent",
            Via::Folder => "folder",
        }
    }

    pub fn parse(s: &str) -> Via {
        match s {
            "owner" => Via::Owner,
            "org" => Via::Org,
            "lent" => Via::Lent,
            _ => Via::Folder,
        }
    }

    /// A transcrição disse de quem é (não é palpite).
    pub fn declared(self) -> bool {
        !matches!(self, Via::Folder)
    }

    /// Texto curto para a interface e a CLI.
    pub fn label(self) -> &'static str {
        match self {
            Via::Owner => "dono declarado",
            Via::Org => "troca de organização",
            Via::Lent => "plano emprestado",
            Via::Folder => "estimado pela pasta",
        }
    }
}

/// Dono em vigor durante a varredura de um arquivo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnerState {
    /// `accountUuid` (vazio quando só se sabe a organização).
    pub acct: String,
    /// `organizationUuid` (vazio quando nada foi declarado).
    pub org: String,
    pub via: Via,
}

impl Default for OwnerState {
    fn default() -> Self {
        Self { acct: String::new(), org: String::new(), via: Via::Folder }
    }
}

impl OwnerState {
    pub fn from_db(acct: String, org: String, via: &str) -> Self {
        Self { acct, org, via: Via::parse(via) }
    }

    /// Nada foi declarado ainda: vale a regra de pasta.
    pub fn is_guess(&self) -> bool {
        !self.via.declared() || (self.acct.is_empty() && self.org.is_empty())
    }
}

/// Varre as linhas de uma transcrição **em ordem** e mantém o dono em vigor.
/// A leitura é incremental: o estado é guardado junto com o offset do arquivo
/// (`files.own_*`), então continuar de onde parou não perde o dono.
#[derive(Debug, Clone, Default)]
pub struct OwnerTracker {
    state: OwnerState,
}

impl OwnerTracker {
    pub fn new(state: OwnerState) -> Self {
        Self { state }
    }

    pub fn state(&self) -> &OwnerState {
        &self.state
    }

    /// Processa uma linha. Devolve `true` se o dono mudou (útil só para testes/diagnóstico).
    pub fn feed(&mut self, line: &str) -> bool {
        // Checagens por substring primeiro: a maioria das linhas é enorme (mensagens) e
        // não tem nada disso.
        if line.len() < 4096 && line.contains("\"session-owner\"") {
            let [ty, acct, org] = top_fields(line, ["type", "accountUuid", "organizationUuid"]);
            if ty == Some("session-owner") {
                if let Some(acct) = acct {
                    let new = OwnerState { acct: acct.into(), org: org.unwrap_or_default().into(), via: Via::Owner };
                    let changed = new != self.state;
                    self.state = new;
                    return changed;
                }
            }
            return false;
        }
        if line.contains("\"credential_org\"") {
            if let Some(org) = org_of_credential_attachment(line) {
                // Mesma organização que o dono declarado: não é fronteira, é só confirmação.
                if self.state.via == Via::Owner && self.state.org == org {
                    return false;
                }
                let new = OwnerState { acct: String::new(), org: org.to_string(), via: Via::Org };
                let changed = new != self.state;
                self.state = new;
                return changed;
            }
        }
        false
    }
}

/// `organizationUuid` de uma linha `attachment` do tipo `credential_org`.
/// Extrai por substring: a linha pode ser grande e só interessa esse campo.
fn org_of_credential_attachment(line: &str) -> Option<&str> {
    let at = line.find("\"credential_org\"")?;
    // O `organizationUuid` vem no mesmo objeto `attachment`, logo depois do tipo.
    let rest = &line[at..];
    let org = quick_str(rest, "organizationUuid")?;
    (!org.is_empty()).then_some(org)
}

/// Identidades (conta + organização) de cada conta configurada, lidas do `.claude.json`.
/// É o que liga o `session-owner`/`credential_org` da transcrição a uma conta do Tandem.
#[derive(Debug, Clone, Default)]
pub struct Identities {
    /// (id da conta, identidade lida do `oauthAccount`).
    pub list: Vec<(String, Identity)>,
}

impl Identities {
    /// Lê o `.claude.json` de cada conta. Contas sem login entram sem identidade.
    pub fn load(cfg: &Config) -> Self {
        Self { list: cfg.accounts.iter().filter_map(|a| Self::of_account(a).map(|i| (a.id.clone(), i))).collect() }
    }

    fn of_account(a: &Account) -> Option<Identity> {
        read_json(&a.global_json()).ok().as_ref().and_then(identity_from_oauth)
    }

    /// Conta do Tandem dona de uma identidade. Casa primeiro pelo par conta+organização
    /// (a chave de identidade), depois só pela organização (o `credential_org` não traz a
    /// conta) e por fim só pela conta.
    pub fn account_of(&self, acct: &str, org: &str) -> Option<&str> {
        let find = |f: &dyn Fn(&Identity) -> bool| self.list.iter().find(|(_, i)| f(i)).map(|(id, _)| id.as_str());
        if !acct.is_empty() && !org.is_empty() {
            if let Some(id) = find(&|i| i.account_uuid.as_deref() == Some(acct) && i.organization_uuid.as_deref() == Some(org)) {
                return Some(id);
            }
        }
        if !org.is_empty() {
            if let Some(id) = find(&|i| i.organization_uuid.as_deref() == Some(org)) {
                return Some(id);
            }
        }
        if !acct.is_empty() {
            return find(&|i| i.account_uuid.as_deref() == Some(acct));
        }
        None
    }

    /// A identidade configurada que corresponde a `(acct, org)`, se houver. Serve para
    /// unir o que a transcrição diz pela metade (`credential_org` só traz a organização).
    pub fn identity_of(&self, acct: &str, org: &str) -> Option<&Identity> {
        let id = self.account_of(acct, org)?;
        self.list.iter().find(|(a, _)| a == id).map(|(_, i)| i)
    }

    /// Rótulo legível de uma identidade (e-mail e organização), para a CLI e a interface.
    pub fn label_of(&self, acct: &str, org: &str) -> String {
        let found = self.list.iter().find(|(_, i)| {
            (!acct.is_empty() && i.account_uuid.as_deref() == Some(acct)) || (!org.is_empty() && i.organization_uuid.as_deref() == Some(org))
        });
        // Conta configurada mas sem login gravado: cai no uuid, que é melhor que "não logado".
        if let Some((_, i)) = found {
            if i.email.is_some() || i.organization.is_some() {
                return i.label();
            }
        }
        if !org.is_empty() {
            return format!("organização {}", &org[..8.min(org.len())]);
        }
        if !acct.is_empty() {
            return format!("conta {}", &acct[..8.min(acct.len())]);
        }
        "desconhecida".into()
    }
}

/// Chave de deduplicação de um arquivo de transcrição: **a conversa**, não a pasta.
/// A mesma `sessionId` copiada em outra conta (ou aberta por outro workspace do VS Code)
/// cai na mesma chave, então cada evento entra uma única vez no banco.
///
/// - `projects/<proj>/<sessão>.jsonl` → `<sessão>`
/// - `projects/<proj>/<sessão>/subagents/<arquivo>.jsonl` → `<sessão>/<arquivo>`
pub fn dedup_key(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy().to_string();
    let parent = path.parent();
    let in_sub = parent.and_then(Path::file_name).is_some_and(|n| n == "subagents");
    if in_sub {
        if let Some(sess) = parent.and_then(Path::parent).and_then(Path::file_name) {
            return format!("{}/{}", sess.to_string_lossy(), stem);
        }
    }
    stem
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: &str = "58488244-pessoal";
    const PORG: &str = "58e2eaa0-pessoal-org";
    const AORG: &str = "47e58d47-trabalho-org";

    fn owner_line(acct: &str, org: &str) -> String {
        format!(r#"{{"type":"session-owner","accountUuid":"{acct}","organizationUuid":"{org}","sessionId":"s1"}}"#)
    }

    fn credential_line(org: &str) -> String {
        format!(
            r#"{{"type":"attachment","attachment":{{"type":"credential_org","organizationUuid":"{org}"}},"timestamp":"2026-11-03T17:56:57.203Z"}}"#
        )
    }

    #[test]
    fn tracker_follows_declared_owner_then_boundaries() {
        let mut t = OwnerTracker::default();
        assert!(t.state().is_guess(), "sem nada declarado, vale a pasta");

        assert!(t.feed(&owner_line(P, PORG)));
        assert_eq!((t.state().acct.as_str(), t.state().org.as_str(), t.state().via), (P, PORG, Via::Owner));

        // Confirmação da mesma organização: não é fronteira.
        assert!(!t.feed(&credential_line(PORG)));
        assert_eq!(t.state().via, Via::Owner);

        // Troca no meio da conversa: passa a valer a outra organização.
        assert!(t.feed(&credential_line(AORG)));
        assert_eq!((t.state().acct.as_str(), t.state().org.as_str(), t.state().via), ("", AORG, Via::Org));
        assert!(!t.state().is_guess());

        // Um `session-owner` depois disso volta a mandar (conversa retomada).
        assert!(t.feed(&owner_line(P, PORG)));
        assert_eq!(t.state().via, Via::Owner);

        // Linhas comuns não mexem em nada.
        assert!(!t.feed(r#"{"type":"assistant","message":{"usage":{"input_tokens":1}}}"#));
        assert_eq!(t.state().via, Via::Owner);
    }

    /// Uma linha `attachment` grande (anexo de arquivo) não deve ser confundida.
    #[test]
    fn ignores_other_attachments() {
        let mut t = OwnerTracker::default();
        let big = format!(r#"{{"type":"attachment","attachment":{{"type":"file","content":"{}"}}}}"#, "x".repeat(50_000));
        assert!(!t.feed(&big));
        assert!(t.state().is_guess());
    }

    #[test]
    fn identity_resolution_prefers_the_pair() {
        let ids = Identities {
            list: vec![
                ("pessoal".into(), Identity { account_uuid: Some(P.into()), organization_uuid: Some(PORG.into()), ..Default::default() }),
                ("trabalho".into(), Identity { account_uuid: Some("97f61462".into()), organization_uuid: Some(AORG.into()), ..Default::default() }),
            ],
        };
        assert_eq!(ids.account_of(P, PORG), Some("pessoal"));
        assert_eq!(ids.account_of("", AORG), Some("trabalho"), "só a organização (credential_org) já resolve");
        assert_eq!(ids.account_of(P, ""), Some("pessoal"));
        assert_eq!(ids.account_of("", "org-desconhecida"), None);
        assert_eq!(ids.account_of("", ""), None);
        assert!(ids.label_of("", AORG).contains('@') || ids.label_of("", AORG).contains("organiza"));
    }

    #[test]
    fn dedup_key_is_the_conversation() {
        let a = Path::new(r"C:\Users\x\.claude\projects\c--p\abc.jsonl");
        let b = Path::new(r"C:\Users\x\.claude-trabalho\projects\c--p-outro\abc.jsonl");
        assert_eq!(dedup_key(a), "abc");
        assert_eq!(dedup_key(a), dedup_key(b), "a mesma conversa em duas contas tem a mesma chave");
        let sub = Path::new(r"C:\Users\x\.claude\projects\c--p\abc\subagents\agent-1.jsonl");
        assert_eq!(dedup_key(sub), "abc/agent-1");
    }
}
