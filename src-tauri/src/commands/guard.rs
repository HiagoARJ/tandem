//! Limite de consumo: uma thread própria vigia os limites de cada conta e PARA as conversas
//! quando o teto escolhido pelo usuário é atingido. O teto é POR CONTA (`Config::guards`): cada
//! uma tem plano e folga próprios.
//!
//! Por que uma thread separada, e não só reagir a cada `rate_limit_event`: o bloqueio também
//! precisa ser DESFEITO sozinho (a janela reinicia, ou o usuário sobe o teto), e isso acontece
//! sem evento nenhum do Claude. A thread reavalia tudo a cada [`POLL`], lendo a mesma medição
//! que o painel de Consumo mostra.
//!
//! O que "parar" significa:
//! 1. toda conversa em andamento que consome o plano da conta é interrompida (como o `Esc`);
//! 2. enquanto a conta estiver acima do teto, [`check`] recusa mensagens novas nela.
//!
//! Limite da medição, para não prometer demais: o percentual só muda quando o Claude informa
//! (`rate_limit_event`), o que acontece ao longo dos turnos. Um turno muito longo pode passar
//! um pouco do teto antes de a próxima leitura chegar; o que se garante é parar na leitura
//! seguinte, não no token exato.

use crate::error::{fail, CmdResult};
use crate::state::{self, blocking, lock};
use serde::Serialize;
use serde_json::json;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;
use tandem_core::config::Guard;
use tandem_core::metrics::limits::{guard_breach, Breach};
use tauri::{AppHandle, Emitter, Manager, Runtime};

/// Intervalo entre duas avaliações.
const POLL: Duration = Duration::from_secs(5);
/// Evento global: o conjunto de contas bloqueadas mudou. Payload: `null` (a tela relê).
pub const GUARD_CHANGED: &str = "guard-changed";

/// Contas atualmente acima do teto, com a janela que estourou.
#[derive(Default)]
pub struct GuardState(Mutex<HashMap<String, Breach>>);

/// Conta bloqueada, para a tela.
#[derive(Debug, Clone, Serialize)]
pub struct Blocked {
    pub account: String,
    #[serde(flatten)]
    pub breach: Breach,
}

/// O limite de uma conta, para a tela.
#[derive(Debug, Clone, Serialize)]
pub struct AccountGuard {
    pub account: String,
    pub enabled: bool,
    pub five_hour: Option<u8>,
    pub seven_day: Option<u8>,
}

#[derive(Debug, Clone, Serialize)]
pub struct GuardView {
    /// Uma entrada por conta configurada, na ordem das contas.
    pub accounts: Vec<AccountGuard>,
    pub blocked: Vec<Blocked>,
}

fn texto(nome: &str, b: &Breach) -> String {
    format!("Limite de consumo atingido na conta {nome}: {} em {:.0}% (teto escolhido: {}%).", b.label, b.percent, b.threshold)
}

/// Recusa o envio se a conta `account` está acima do teto. Chamado pelo `chat_send`.
pub fn check<R: Runtime>(app: &AppHandle<R>, account: &str) -> CmdResult<()> {
    let Some(st) = app.try_state::<GuardState>() else { return Ok(()) };
    let Some(b) = lock(&st.0).get(account).cloned() else { return Ok(()) };
    let cfg = state::config(app);
    let nome = cfg.account(account).map(|a| a.name.clone()).unwrap_or_else(|| account.to_string());
    Err(fail(format!(
        "{} A conversa volta a aceitar mensagens quando a janela reiniciar ou quando você subir o teto em Consumo > Exportar e alertas.",
        texto(&nome, &b)
    )))
}

/// Uma passada: reavalia cada conta e aplica as mudanças (bloquear, desbloquear, parar).
fn tick<R: Runtime>(app: &AppHandle<R>) {
    let Some(st) = app.try_state::<GuardState>() else { return };
    let cfg = state::config(app);
    let agora = chrono::Utc::now().timestamp();
    let mut novo: HashMap<String, Breach> = HashMap::new();
    for acc in &cfg.accounts {
        let g = cfg.guard_of(&acc.id);
        if !g.enabled {
            continue;
        }
        if let Some(b) = super::metrics::current_limits(app, acc).and_then(|l| guard_breach(&l, &g, agora)) {
            novo.insert(acc.id.clone(), b);
        }
    }
    let antes = std::mem::replace(&mut *lock(&st.0), novo.clone());
    if antes == novo {
        return;
    }
    // Contas que ACABARAM de estourar (ou estouraram em outra janela): para as conversas e avisa.
    for (id, b) in &novo {
        if antes.get(id).is_some_and(|a| a.kind == b.kind && a.resets_at == b.resets_at) {
            continue;
        }
        let nome = cfg.account(id).map(|a| a.name.clone()).unwrap_or_else(|| id.clone());
        let msg = texto(&nome, b);
        let paradas = super::chat::stop_account(app, id, &format!("{msg} Conversa interrompida."));
        super::metrics::notify(
            app,
            "Limite de consumo",
            &format!("{msg} {paradas} conversa(s) interrompida(s)."),
            json!({ "kind": "guard", "account": id }),
        );
    }
    let _ = app.emit(GUARD_CHANGED, serde_json::Value::Null);
}

fn view<R: Runtime>(app: &AppHandle<R>) -> GuardView {
    let cfg = state::config(app);
    let blocked = app
        .try_state::<GuardState>()
        .map(|st| lock(&st.0).iter().map(|(account, breach)| Blocked { account: account.clone(), breach: breach.clone() }).collect())
        .unwrap_or_default();
    let accounts = cfg
        .accounts
        .iter()
        .map(|a| {
            let g = cfg.guard_of(&a.id);
            AccountGuard { account: a.id.clone(), enabled: g.enabled, five_hour: g.five_hour, seven_day: g.seven_day }
        })
        .collect();
    GuardView { accounts, blocked }
}

#[tauri::command(rename_all = "snake_case")]
pub async fn guard_get<R: Runtime>(app: AppHandle<R>) -> CmdResult<GuardView> {
    Ok(view(&app))
}

/// Grava o limite da conta `account` e reavalia na hora (subir o teto desbloqueia sem esperar a
/// próxima passada).
#[tauri::command(rename_all = "snake_case")]
pub async fn guard_set<R: Runtime>(
    app: AppHandle<R>,
    account: String,
    enabled: bool,
    five_hour: Option<u8>,
    seven_day: Option<u8>,
) -> CmdResult<GuardView> {
    if state::config(&app).account(&account).is_none() {
        return Err(fail(format!("conta '{account}' não existe")));
    }
    for t in [five_hour, seven_day].into_iter().flatten() {
        if !(1..=100).contains(&t) {
            return Err(fail(format!("teto inválido: {t}% (use de 1 a 100)")));
        }
    }
    if enabled && five_hour.is_none() && seven_day.is_none() {
        return Err(fail("informe um teto para a sessão de 5h, para a semana, ou para as duas"));
    }
    let app2 = app.clone();
    blocking(move || {
        let g = Guard { enabled, five_hour, seven_day };
        state::mutate_config(&app2, |c| {
            // Limite desligado e sem tetos não precisa ocupar lugar no arquivo.
            if g == Guard::default() {
                c.guards.remove(&account);
            } else {
                c.guards.insert(account.clone(), g);
            }
            Ok(())
        })?;
        tick(&app2);
        Ok(view(&app2))
    })
    .await
}

pub fn setup<R: Runtime>(app: &mut tauri::App<R>) -> anyhow::Result<()> {
    app.manage(GuardState::default());
    let h = app.handle().clone();
    std::thread::Builder::new().name("tandem-guard".into()).spawn(move || loop {
        std::thread::sleep(POLL);
        tick(&h);
    })?;
    Ok(())
}

command_group!(guard_get, guard_set);
