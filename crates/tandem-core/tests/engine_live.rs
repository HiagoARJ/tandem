//! Testes de integração contra o CLI real (`claude.exe`). Gastam o plano da conta pessoal,
//! então ficam `#[ignore]`: rode com `cargo test -p tandem-core --test engine_live -- --ignored --test-threads=1`.
//!
//! Regras: só a conta pessoal (sem `CLAUDE_CONFIG_DIR`), modelo Haiku, prompts mínimos,
//! `cwd` numa pasta temporária vazia. Cada teste grava o tráfego em `tests/fixtures/<nome>.jsonl`,
//! que os testes não ignorados (`engine_fixtures.rs`) reproduzem sem gastar tokens.

use tandem_core::config::Config;
use tandem_core::engine::{self, EngineEvent, EngineHandle, PermissionDecision, PermissionMode, SpawnOptions};
use std::path::PathBuf;
use std::time::Duration;
use tokio::sync::mpsc::UnboundedReceiver;

const MODEL: &str = "claude-haiku-5-5";
const TURN_TIMEOUT: Duration = Duration::from_secs(180);

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join(format!("{name}.jsonl"))
}

/// Opções econômicas: Haiku, esforço baixo e, quando `lean`, sem settings do usuário
/// (sem plugins/hooks) e sem MCP, para o prompt de sistema ficar pequeno e as permissões previsíveis.
fn opts(dir: &std::path::Path, name: &str, mode: PermissionMode, lean: bool) -> SpawnOptions {
    let mut extra = vec![];
    if lean {
        extra.extend(["--setting-sources", "project,local", "--strict-mcp-config"].map(String::from));
    }
    SpawnOptions {
        cwd: dir.to_path_buf(),
        model: Some(MODEL.into()),
        effort: Some("low".into()),
        permission_mode: mode,
        extra_args: extra,
        record: Some(fixture(name)),
        ..Default::default()
    }
}

async fn start(o: SpawnOptions) -> (EngineHandle, UnboundedReceiver<EngineEvent>) {
    let cfg = Config::default();
    let acc = cfg.default_account().clone();
    assert!(acc.env().is_none(), "os testes usam só a conta pessoal");
    engine::spawn(&cfg, &acc, o).await.expect("spawn")
}

/// Lê eventos até `stop` devolver true (inclusive) ou o processo sair. Devolve todos os lidos.
async fn until(rx: &mut UnboundedReceiver<EngineEvent>, mut stop: impl FnMut(&EngineEvent) -> bool) -> Vec<EngineEvent> {
    let mut out = vec![];
    let deadline = tokio::time::Instant::now() + TURN_TIMEOUT;
    loop {
        let ev = tokio::time::timeout_at(deadline, rx.recv()).await.expect("timeout esperando evento").expect("canal fechado");
        let done = stop(&ev) || matches!(ev, EngineEvent::Exited(_));
        if let EngineEvent::Stderr(s) = &ev {
            eprintln!("[stderr] {s}");
        }
        out.push(ev);
        if done {
            return out;
        }
    }
}

fn is_result(e: &EngineEvent) -> bool {
    matches!(e, EngineEvent::Result(_))
}

fn text_of(evs: &[EngineEvent]) -> String {
    evs.iter()
        .filter_map(|e| match e {
            EngineEvent::TextDelta { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

fn last_result(evs: &[EngineEvent]) -> &engine::ResultInfo {
    evs.iter()
        .rev()
        .find_map(|e| match e {
            EngineEvent::Result(r) => Some(r),
            _ => None,
        })
        .expect("sem result")
}

async fn finish(h: &EngineHandle, rx: &mut UnboundedReceiver<EngineEvent>) {
    h.shutdown(Duration::from_secs(10)).await;
    let _ = until(rx, |_| false).await;
}

/// 0) Só `initialize`, sem mensagem: não chama a API.
#[tokio::test]
#[ignore]
async fn live_initialize_only() {
    let dir = tempfile::tempdir().unwrap();
    let (h, mut rx) = start(opts(dir.path(), "live_initialize", PermissionMode::Default, false)).await;
    let init = h.initialize_response().expect("initialize");
    assert!(init.commands.iter().any(|c| c.name == "compact"), "{:?}", init.commands.iter().map(|c| &c.name).collect::<Vec<_>>());
    eprintln!("models: {:?}", init.models.iter().map(|m| &m.value).collect::<Vec<_>>());
    finish(&h, &mut rx).await;
}

/// 1) Prompt simples com streaming e `result` (settings completas da conta, para gravar o init real).
#[tokio::test]
#[ignore]
async fn live_simple_prompt() {
    let dir = tempfile::tempdir().unwrap();
    let (h, mut rx) = start(opts(dir.path(), "live_simple", PermissionMode::Default, false)).await;
    h.send_user("Reply with exactly: ok", &[]).unwrap();
    let evs = until(&mut rx, is_result).await;
    let init = evs.iter().find_map(|e| if let EngineEvent::Init(i) = e { Some(i) } else { None }).expect("init");
    eprintln!("slash_commands: {:?}", init.slash_commands);
    assert!(!init.session_id.is_empty());
    assert!(evs.iter().any(|e| matches!(e, EngineEvent::TextDelta { .. })), "sem streaming");
    assert!(evs.iter().any(|e| matches!(e, EngineEvent::Assistant(_))));
    let r = last_result(&evs);
    assert!(!r.is_error, "{r:?}");
    assert!(text_of(&evs).to_lowercase().contains("ok"));
    assert_eq!(h.session_id().as_deref(), Some(r.session_id.as_str()));
    finish(&h, &mut rx).await;
}

/// 2) Duas escritas no mesmo turno: a primeira permitida, a segunda negada.
#[tokio::test]
#[ignore]
async fn live_permission_allow_and_deny() {
    let dir = tempfile::tempdir().unwrap();
    let (h, mut rx) = start(opts(dir.path(), "live_permission", PermissionMode::Default, true)).await;
    h.send_user(
        "Use the Write tool to create a.txt containing x. After that, use the Write tool to create b.txt containing y. Use no other tools and do not explain.",
        &[],
    )
    .unwrap();
    let mut asked = 0;
    let evs = until(&mut rx, |e| {
        if let EngineEvent::PermissionRequest(p) = e {
            asked += 1;
            assert_eq!(p.tool_name, "Write");
            let decision = if p.input["file_path"].as_str().unwrap_or("").ends_with("a.txt") {
                PermissionDecision::allow()
            } else {
                PermissionDecision::deny("not now")
            };
            h.respond_permission(&p.request_id, decision).unwrap();
        }
        is_result(e)
    })
    .await;
    assert!(asked >= 2, "esperava 2 pedidos, veio {asked}");
    assert!(evs.iter().any(|e| matches!(e, EngineEvent::ToolResult(_))));
    assert!(dir.path().join("a.txt").exists());
    assert!(!dir.path().join("b.txt").exists());
    let r = last_result(&evs);
    eprintln!("denials: {:?}", r.permission_denials);
    finish(&h, &mut rx).await;
}

/// 3) Interrupt no meio do streaming; depois set_model e set_permission_mode (sem custo de API).
#[tokio::test]
#[ignore]
async fn live_interrupt_and_controls() {
    let dir = tempfile::tempdir().unwrap();
    let (h, mut rx) = start(opts(dir.path(), "live_interrupt", PermissionMode::Default, true)).await;
    h.send_user("Count from 1 to 400, one number per line, no other text.", &[]).unwrap();
    let mut evs = until(&mut rx, |e| matches!(e, EngineEvent::TextDelta { .. }) || is_result(e)).await;
    h.interrupt().await.expect("interrupt");
    evs.extend(until(&mut rx, is_result).await);
    let r = last_result(&evs);
    eprintln!("result após interrupt: subtype={} is_error={} errors={:?}", r.subtype, r.is_error, r.errors);
    assert!(!text_of(&evs).contains("400"), "não interrompeu");

    h.set_permission_mode(PermissionMode::AcceptEdits).await.expect("set_permission_mode");
    h.set_model(Some("sonnet")).await.expect("set_model");
    h.set_effort(Some("medium")).await.expect("set_effort");
    // Erro do CLI vira Err (modo inválido).
    let bad = h.control(serde_json::json!({"subtype":"set_permission_mode","mode":"nope"})).await;
    eprintln!("modo inválido: {bad:?}");
    assert!(bad.is_err());
    finish(&h, &mut rx).await;
}

/// 4) Resume: a segunda sessão lembra o contexto da primeira. Testa também um slash command local.
#[tokio::test]
#[ignore]
async fn live_resume() {
    let dir = tempfile::tempdir().unwrap();
    let (h, mut rx) = start(opts(dir.path(), "live_resume_a", PermissionMode::Default, true)).await;
    h.send_user("Remember the code word PAPAYA. Reply with only: ok", &[]).unwrap();
    let evs = until(&mut rx, is_result).await;
    let sid = last_result(&evs).session_id.clone();
    finish(&h, &mut rx).await;

    let mut o = opts(dir.path(), "live_resume_b", PermissionMode::Default, true);
    o.resume = Some(sid.clone());
    let (h, mut rx) = start(o).await;
    assert_eq!(h.session_id().as_deref(), Some(sid.as_str()));
    h.send_user("What is the code word? Reply with only the word.", &[]).unwrap();
    let evs = until(&mut rx, is_result).await;
    assert!(text_of(&evs).to_uppercase().contains("PAPAYA"), "{}", text_of(&evs));
    assert_eq!(last_result(&evs).session_id, sid);
    // Slash command local (não chama o modelo).
    h.send_user("/context", &[]).unwrap();
    let evs = until(&mut rx, is_result).await;
    eprintln!("/context -> {:?}", last_result(&evs).result.as_deref().map(|s| s.chars().take(200).collect::<String>()));
    finish(&h, &mut rx).await;
}

/// 5) Plan mode: ExitPlanMode chega como can_use_tool; aprovar troca para acceptEdits.
#[tokio::test]
#[ignore]
async fn live_plan_mode() {
    let dir = tempfile::tempdir().unwrap();
    let (h, mut rx) = start(opts(dir.path(), "live_plan", PermissionMode::Plan, true)).await;
    h.send_user(
        "Task: create plan.txt containing hi. Do not explore or read anything. Immediately call ExitPlanMode with a one-line plan, then do the task.",
        &[],
    )
    .unwrap();
    let mut saw_plan = false;
    let mut other_asks = 0;
    let evs = until(&mut rx, |e| {
        if let EngineEvent::PermissionRequest(p) = e {
            if p.is_exit_plan_mode() {
                saw_plan = true;
                eprintln!("plano: {:?}", p.plan());
                h.respond_permission(&p.request_id, PermissionDecision::approve_plan(PermissionMode::AcceptEdits)).unwrap();
            } else {
                other_asks += 1;
                h.respond_permission(&p.request_id, PermissionDecision::allow()).unwrap();
            }
        }
        is_result(e)
    })
    .await;
    assert!(saw_plan, "ExitPlanMode não chegou");
    eprintln!("outros pedidos depois do plano: {other_asks}; modo: {:?}", h.permission_mode());
    assert!(dir.path().join("plan.txt").exists());
    let _ = evs;
    finish(&h, &mut rx).await;
}

/// 6) AskUserQuestion: a resposta vai em updatedInput.answers.
#[tokio::test]
#[ignore]
async fn live_ask_user_question() {
    let dir = tempfile::tempdir().unwrap();
    let (h, mut rx) = start(opts(dir.path(), "live_ask", PermissionMode::Default, true)).await;
    h.send_user("Use the AskUserQuestion tool once to ask me to pick a color (options: Red, Blue). Then reply with only the color I picked.", &[])
        .unwrap();
    let mut asked = false;
    let evs = until(&mut rx, |e| {
        if let EngineEvent::PermissionRequest(p) = e {
            assert!(p.is_ask_user_question(), "{}", p.tool_name);
            asked = true;
            let q = p.input["questions"][0]["question"].as_str().unwrap().to_string();
            h.respond_permission(&p.request_id, PermissionDecision::answer_questions(&p.input, [(q, "Blue")])).unwrap();
        }
        is_result(e)
    })
    .await;
    assert!(asked);
    assert!(text_of(&evs).contains("Blue"), "{}", text_of(&evs));
    finish(&h, &mut rx).await;
}
