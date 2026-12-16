//! Testes do motor sem gastar tokens, a partir do tráfego real gravado em `tests/fixtures/`
//! (gravado por `engine_live.rs` contra o CLI 2.1.310).
//!
//! Dois níveis:
//! 1. parsing: toda linha de saída vira `Incoming` e `EngineEvent` (e serializa para a UI);
//! 2. replay: o binário `tandem-fake-claude` reproduz a fixture como se fosse o CLI e confere,
//!    linha a linha, que o motor escreveu no stdin exatamente o que foi gravado
//!    (initialize, mensagens, respostas de permissão, interrupt, set_model...).

use tandem_core::engine::protocol::{self, Incoming};
use tandem_core::engine::{self, EngineEvent, EngineHandle, InitializeResponse, PermissionDecision, PermissionMode, SpawnOptions};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::sync::mpsc::UnboundedReceiver;

const FIXTURES: &[&str] =
    &["live_initialize", "live_simple", "live_permission", "live_interrupt", "live_resume_a", "live_resume_b", "live_plan", "live_ask"];

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join(format!("{name}.jsonl"))
}

/// Registros `(dir, msg)` da fixture.
fn records(name: &str) -> Vec<(String, Value)> {
    std::fs::read_to_string(fixture(name))
        .unwrap()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| {
            let v: Value = serde_json::from_str(l).unwrap();
            let dir = v["dir"].as_str().unwrap().to_string();
            let msg = if v.get("msg").is_some() { v["msg"].clone() } else { v["text"].clone() };
            (dir, msg)
        })
        .collect()
}

/// Eventos que o motor geraria para as linhas de saída (sem processo).
fn events(name: &str) -> Vec<EngineEvent> {
    records(name).into_iter().filter(|(d, _)| d == "out").filter_map(|(_, m)| engine::to_event(Incoming::parse(m))).collect()
}

fn result(evs: &[EngineEvent]) -> Vec<&engine::ResultInfo> {
    evs.iter().filter_map(|e| if let EngineEvent::Result(r) = e { Some(r) } else { None }).collect()
}

fn text(evs: &[EngineEvent]) -> String {
    evs.iter().filter_map(|e| if let EngineEvent::TextDelta { text, .. } = e { Some(text.as_str()) } else { None }).collect()
}

fn permission_requests(evs: &[EngineEvent]) -> Vec<&engine::PermissionRequest> {
    evs.iter().filter_map(|e| if let EngineEvent::PermissionRequest(p) = e { Some(p) } else { None }).collect()
}

// ---------------------------------------------------------------------------
// 1. Parsing
// ---------------------------------------------------------------------------

#[test]
fn every_fixture_line_parses_and_serializes() {
    for name in FIXTURES {
        let recs = records(name);
        assert!(!recs.is_empty(), "{name} vazia");
        for (dir, msg) in &recs {
            if dir != "out" {
                continue;
            }
            let inc = Incoming::parse(msg.clone());
            assert!(!matches!(inc, Incoming::Other(_)), "{name}: tipo não mapeado: {}", msg["type"]);
            if let Some(ev) = engine::to_event(inc) {
                serde_json::to_string(&ev).unwrap_or_else(|e| panic!("{name}: evento não serializa: {e}"));
            }
        }
    }
}

#[test]
fn initialize_response() {
    let recs = records("live_initialize");
    let resp = recs
        .iter()
        .find_map(|(d, m)| match Incoming::parse(m.clone()) {
            Incoming::ControlResponse { request_id, ok: true, response, .. } if d == "out" && request_id == "duo-1" => Some(response),
            _ => None,
        })
        .expect("resposta do initialize");
    let init = InitializeResponse::from_value(&resp);
    for c in ["compact", "context", "clear", "model", "effort"] {
        assert!(init.commands.iter().any(|x| x.name == c), "sem /{c}");
    }
    let haiku = init.models.iter().find(|m| m.value == "haiku").expect("alias haiku");
    assert_eq!(haiku.resolved_model.as_deref(), Some("claude-haiku-5-5"));
    assert!(init.account.get("subscriptionType").is_some());
}

#[test]
fn simple_prompt_events() {
    let evs = events("live_simple");
    let init = evs.iter().find_map(|e| if let EngineEvent::Init(i) = e { Some(i) } else { None }).unwrap();
    assert_eq!(init.model, "claude-haiku-5-5");
    assert_eq!(init.permission_mode, "default");
    assert!(init.slash_commands.iter().any(|c| c == "compact"));
    assert!(init.tools.iter().any(|t| t == "Write"));
    assert_eq!(text(&evs), "ok");
    assert!(evs.iter().any(|e| matches!(e, EngineEvent::RateLimit(v) if v["rate_limit_info"]["status"].is_string())));
    let r = result(&evs);
    assert_eq!(r.len(), 1);
    assert_eq!(r[0].subtype, "success");
    assert!(!r[0].is_error);
    assert_eq!(r[0].result.as_deref(), Some("ok"));
    assert!(r[0].total_cost_usd > 0.0);
    assert_eq!(r[0].session_id, init.session_id);
    assert!(r[0].model_usage.get("claude-haiku-5-5").is_some());
}

#[test]
fn permission_events_and_responses() {
    let recs = records("live_permission");
    let evs = events("live_permission");
    let reqs = permission_requests(&evs);
    assert_eq!(reqs.len(), 2);
    assert!(reqs.iter().all(|p| p.tool_name == "Write" && !p.tool_use_id.is_empty()));
    // "Sempre permitir" de Write sugere trocar a sessão para acceptEdits.
    assert_eq!(reqs[0].permission_suggestions[0]["type"], "setMode");
    assert_eq!(reqs[0].permission_suggestions[0]["mode"], "acceptEdits");
    // As respostas gravadas são exatamente o que PermissionDecision gera.
    let sent: Vec<&Value> = recs.iter().filter(|(d, m)| d == "in" && m["type"] == "control_response").map(|(_, m)| m).collect();
    assert_eq!(sent.len(), 2);
    assert_eq!(*sent[0], protocol::control_response_success(&reqs[0].request_id, PermissionDecision::allow().to_response(reqs[0])));
    assert_eq!(*sent[1], protocol::control_response_success(&reqs[1].request_id, PermissionDecision::deny("not now").to_response(reqs[1])));
    // Resultado de ferramenta: o negado vem com is_error.
    let tool_results: Vec<&Value> = evs.iter().filter_map(|e| if let EngineEvent::ToolResult(v) = e { Some(v) } else { None }).collect();
    assert_eq!(tool_results.len(), 2);
    assert_eq!(tool_results[1]["message"]["content"][0]["is_error"], true);
    assert_eq!(result(&evs)[0].permission_denials.len(), 1);
}

#[test]
fn interrupt_events() {
    let evs = events("live_interrupt");
    let r = result(&evs);
    assert_eq!(r[0].subtype, "error_during_execution");
    assert!(r[0].is_error);
    assert!(evs.iter().any(|e| matches!(e, EngineEvent::User(v) if v["message"]["content"][0]["text"] == "[Request interrupted by user]")));
    assert!(evs.iter().any(|e| matches!(e, EngineEvent::Assistant(v) if v["aborted"] == true)));
    // set_permission_mode gera um system/status com o modo novo.
    assert!(evs.iter().any(|e| matches!(e, EngineEvent::System { subtype, raw } if subtype == "status" && raw["permissionMode"] == "acceptEdits")));
}

#[test]
fn resume_keeps_session() {
    let a = result(&events("live_resume_a"))[0].session_id.clone();
    let evs_b = events("live_resume_b");
    let rb = result(&evs_b);
    assert_eq!(rb[0].session_id, a);
    assert!(text(&evs_b).contains("PAPAYA"));
    // `/context` é comando local: result sem chamada à API e com `local_command`.
    assert_eq!(rb[1].raw["local_command"], "context");
    assert_eq!(rb[1].duration_api_ms, 0);
    assert!(rb[1].result.as_deref().unwrap_or("").contains("Context Usage"));
}

#[test]
fn plan_mode_events() {
    let recs = records("live_plan");
    let evs = events("live_plan");
    let init = evs.iter().find_map(|e| if let EngineEvent::Init(i) = e { Some(i) } else { None }).unwrap();
    assert_eq!(init.permission_mode, "plan");
    let plan = permission_requests(&evs).into_iter().find(|p| p.is_exit_plan_mode()).expect("ExitPlanMode");
    assert!(plan.plan().unwrap().contains("plan.txt"));
    assert!(plan.input.get("planFilePath").is_some());
    let sent = recs.iter().find(|(d, m)| d == "in" && m["type"] == "control_response").map(|(_, m)| m).unwrap();
    assert_eq!(
        *sent,
        protocol::control_response_success(&plan.request_id, PermissionDecision::approve_plan(PermissionMode::AcceptEdits).to_response(plan))
    );
    assert!(evs.iter().any(|e| matches!(e, EngineEvent::System { subtype, raw } if subtype == "status" && raw["permissionMode"] == "acceptEdits")));
    // Thinking chega em stream (texto vazio por padrão: thinking_display = "updates").
    assert!(evs.iter().any(|e| matches!(e, EngineEvent::ThinkingDelta { .. })));
    assert!(evs.iter().any(|e| matches!(e, EngineEvent::System { subtype, .. } if subtype == "thinking_tokens")));
}

#[test]
fn ask_user_question_events() {
    let recs = records("live_ask");
    let evs = events("live_ask");
    let ask = permission_requests(&evs).into_iter().find(|p| p.is_ask_user_question()).expect("AskUserQuestion");
    let q = ask.input["questions"][0]["question"].as_str().unwrap();
    assert_eq!(ask.input["questions"][0]["options"].as_array().unwrap().len(), 2);
    let sent = recs.iter().find(|(d, m)| d == "in" && m["type"] == "control_response").map(|(_, m)| m).unwrap();
    assert_eq!(
        *sent,
        protocol::control_response_success(&ask.request_id, PermissionDecision::answer_questions(&ask.input, [(q, "Blue")]).to_response(ask))
    );
    assert_eq!(result(&evs)[0].result.as_deref(), Some("Blue"));
}

// ---------------------------------------------------------------------------
// 2. Replay com processo (CLI falso)
// ---------------------------------------------------------------------------

async fn start_fake(name: &str, dir: &Path) -> (EngineHandle, UnboundedReceiver<EngineEvent>) {
    let opts = SpawnOptions {
        cwd: dir.to_path_buf(),
        env: vec![("DUO_FAKE_FIXTURE".into(), fixture(name).to_string_lossy().into_owned())],
        ..Default::default()
    };
    engine::spawn_program(Path::new(env!("CARGO_BIN_EXE_tandem-fake-claude")), None, opts).await.expect("spawn fake")
}

async fn until(rx: &mut UnboundedReceiver<EngineEvent>, mut stop: impl FnMut(&EngineEvent) -> bool) -> Vec<EngineEvent> {
    let mut out = vec![];
    loop {
        let ev = tokio::time::timeout(Duration::from_secs(20), rx.recv()).await.expect("timeout").expect("canal fechado");
        if let EngineEvent::Stderr(s) = &ev {
            assert!(!s.starts_with("MISMATCH"), "o motor escreveu algo diferente do gravado: {s}");
        }
        let done = stop(&ev) || matches!(ev, EngineEvent::Exited(_));
        out.push(ev);
        if done {
            return out;
        }
    }
}

/// Fecha o stdin e confere que o CLI falso consumiu a fixture inteira sem divergências.
async fn finish_clean(h: &EngineHandle, rx: &mut UnboundedReceiver<EngineEvent>) {
    h.close_stdin();
    let evs = until(rx, |_| false).await;
    assert!(matches!(evs.last(), Some(EngineEvent::Exited(Some(0)))), "{:?}", evs.last());
    assert!(!h.is_alive());
    assert!(h.send_user("x", &[]).is_err());
}

fn is_result(e: &EngineEvent) -> bool {
    matches!(e, EngineEvent::Result(_))
}

#[tokio::test]
async fn replay_simple() {
    let dir = tempfile::tempdir().unwrap();
    let (h, mut rx) = start_fake("live_simple", dir.path()).await;
    assert!(h.initialize_response().unwrap().commands.iter().any(|c| c.name == "compact"));
    h.send_user("Reply with exactly: ok", &[]).unwrap();
    let evs = until(&mut rx, is_result).await;
    assert_eq!(text(&evs), "ok");
    assert_eq!(h.model().as_deref(), Some("claude-haiku-5-5"));
    assert_eq!(h.session_id(), Some(result(&evs)[0].session_id.clone()));
    assert!(h.init_info().is_some());
    finish_clean(&h, &mut rx).await;
}

#[tokio::test]
async fn replay_permission() {
    let dir = tempfile::tempdir().unwrap();
    let (h, mut rx) = start_fake("live_permission", dir.path()).await;
    h.send_user(
        "Use the Write tool to create a.txt containing x. After that, use the Write tool to create b.txt containing y. Use no other tools and do not explain.",
        &[],
    )
    .unwrap();
    let mut n = 0;
    until(&mut rx, |e| {
        if let EngineEvent::PermissionRequest(p) = e {
            n += 1;
            assert_eq!(h.pending_permissions().len(), 1);
            let d = if n == 1 { PermissionDecision::allow() } else { PermissionDecision::deny("not now") };
            h.respond_permission(&p.request_id, d).unwrap();
            // Responder duas vezes é erro.
            assert!(h.respond_permission(&p.request_id, PermissionDecision::allow()).is_err());
        }
        is_result(e)
    })
    .await;
    assert_eq!(n, 2);
    assert!(h.pending_permissions().is_empty());
    finish_clean(&h, &mut rx).await;
}

#[tokio::test]
async fn replay_interrupt_and_controls() {
    let dir = tempfile::tempdir().unwrap();
    let (h, mut rx) = start_fake("live_interrupt", dir.path()).await;
    h.send_user("Count from 1 to 400, one number per line, no other text.", &[]).unwrap();
    until(&mut rx, |e| matches!(e, EngineEvent::TextDelta { .. })).await;
    h.interrupt().await.unwrap();
    let evs = until(&mut rx, is_result).await;
    assert_eq!(result(&evs)[0].subtype, "error_during_execution");
    h.set_permission_mode(PermissionMode::AcceptEdits).await.unwrap();
    assert_eq!(h.permission_mode().as_deref(), Some("acceptEdits"));
    h.set_model(Some("sonnet")).await.unwrap();
    h.set_effort(Some("medium")).await.unwrap();
    let err = h.control(serde_json::json!({"subtype":"set_permission_mode","mode":"nope"})).await.unwrap_err();
    assert!(err.to_string().contains("Cannot set permission mode"), "{err}");
    finish_clean(&h, &mut rx).await;
}

#[tokio::test]
async fn replay_plan_and_ask() {
    let dir = tempfile::tempdir().unwrap();
    let (h, mut rx) = start_fake("live_plan", dir.path()).await;
    h.send_user(
        "Task: create plan.txt containing hi. Do not explore or read anything. Immediately call ExitPlanMode with a one-line plan, then do the task.",
        &[],
    )
    .unwrap();
    until(&mut rx, |e| {
        if let EngineEvent::PermissionRequest(p) = e {
            assert!(p.is_exit_plan_mode());
            h.respond_permission(&p.request_id, PermissionDecision::approve_plan(PermissionMode::AcceptEdits)).unwrap();
        }
        is_result(e)
    })
    .await;
    assert_eq!(h.permission_mode().as_deref(), Some("acceptEdits"));
    finish_clean(&h, &mut rx).await;

    let (h, mut rx) = start_fake("live_ask", dir.path()).await;
    h.send_user("Use the AskUserQuestion tool once to ask me to pick a color (options: Red, Blue). Then reply with only the color I picked.", &[])
        .unwrap();
    let evs = until(&mut rx, |e| {
        if let EngineEvent::PermissionRequest(p) = e {
            let q = p.input["questions"][0]["question"].as_str().unwrap().to_string();
            h.respond_permission(&p.request_id, PermissionDecision::answer_questions(&p.input, [(q, "Blue")])).unwrap();
        }
        is_result(e)
    })
    .await;
    assert_eq!(text(&evs), "Blue");
    finish_clean(&h, &mut rx).await;
}

#[tokio::test]
async fn replay_resume_with_local_command() {
    let dir = tempfile::tempdir().unwrap();
    let (h, mut rx) = start_fake("live_resume_b", dir.path()).await;
    h.send_user("What is the code word? Reply with only the word.", &[]).unwrap();
    let evs = until(&mut rx, is_result).await;
    assert!(text(&evs).contains("PAPAYA"));
    h.send_user("/context", &[]).unwrap();
    let evs = until(&mut rx, is_result).await;
    assert_eq!(result(&evs)[0].raw["local_command"], "context");
    finish_clean(&h, &mut rx).await;
}

#[tokio::test]
async fn kill_and_dead_process() {
    let dir = tempfile::tempdir().unwrap();
    let (h, mut rx) = start_fake("live_simple", dir.path()).await;
    h.kill();
    let evs = until(&mut rx, |_| false).await;
    assert!(matches!(evs.last(), Some(EngineEvent::Exited(_))));
    assert!(!h.is_alive());
    assert!(h.interrupt().await.is_err());
}

#[tokio::test]
async fn dropping_all_handles_closes_cli() {
    let dir = tempfile::tempdir().unwrap();
    let (h, mut rx) = start_fake("live_initialize", dir.path()).await;
    let h2 = h.clone();
    drop(h);
    assert!(h2.is_alive());
    drop(h2);
    let evs = until(&mut rx, |_| false).await;
    assert!(matches!(evs.last(), Some(EngineEvent::Exited(Some(0)))), "{:?}", evs.last());
}

#[tokio::test]
async fn spawn_fails_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    // Fixture inexistente: o CLI falso morre antes do initialize.
    let opts = SpawnOptions {
        cwd: dir.path().to_path_buf(),
        env: vec![("DUO_FAKE_FIXTURE".into(), dir.path().join("nada.jsonl").to_string_lossy().into_owned())],
        ..Default::default()
    };
    let err = engine::spawn_program(Path::new(env!("CARGO_BIN_EXE_tandem-fake-claude")), None, opts).await.unwrap_err();
    assert!(format!("{err:#}").contains("initialize"), "{err:#}");
    let bad_cwd = SpawnOptions { cwd: dir.path().join("nao-existe"), ..Default::default() };
    assert!(engine::spawn_program(Path::new("claude"), None, bad_cwd).await.is_err());
}
