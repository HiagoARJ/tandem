//! Um processo `claude.exe` por conversa, falando `stream-json` por stdin/stdout.
//!
//! Fluxo: [`spawn`] inicia o CLI, manda `initialize` e espera a resposta. A partir daí:
//! - [`EngineHandle::send_user`] manda mensagens (texto e imagens; slash commands vão como texto);
//! - os eventos chegam no `UnboundedReceiver<EngineEvent>` devolvido junto do handle;
//! - pedidos de permissão chegam como [`EngineEvent::PermissionRequest`] e são respondidos
//!   com [`EngineHandle::respond_permission`].
//!
//! O processo continua vivo entre turnos (cada mensagem é um turno, que termina com
//! [`EngineEvent::Result`]). Fechar o stdin ([`EngineHandle::shutdown`]) encerra o CLI.

use super::permissions::{PendingPermissions, PermissionDecision};
use super::protocol::{self, ImageInput, Incoming, InitInfo, InitializeResponse, PermissionMode, PermissionRequest, ResultInfo, StreamDelta};
use crate::accounts;
use crate::config::{Account, Config};
use anyhow::{anyhow, bail, Context, Result};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::{mpsc, oneshot};

/// Prazo para o `initialize` (o CLI carrega plugins, MCP e hooks antes de responder).
const INIT_TIMEOUT: Duration = Duration::from_secs(120);
/// Prazo para os demais pedidos de controle (interrupt, set_model...).
const CONTROL_TIMEOUT: Duration = Duration::from_secs(30);
/// Quantas linhas de stderr guardar para mensagens de erro.
const STDERR_TAIL: usize = 50;

/// `CREATE_NO_WINDOW`: o app é GUI, então o CLI não deve abrir console.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Opções de uma conversa.
#[derive(Debug, Clone, Default)]
pub struct SpawnOptions {
    /// Pasta do projeto (vira o `cwd` do CLI e define onde a transcrição é gravada).
    pub cwd: PathBuf,
    /// Retomar esta sessão (`--resume <id>`).
    pub resume: Option<String>,
    /// Com `resume`: cria um novo session_id a partir da sessão retomada (`--fork-session`).
    pub fork: bool,
    /// Usar um session_id específico numa conversa nova (`--session-id <uuid>`).
    pub session_id: Option<String>,
    /// `--model` (alias como `sonnet`/`opus`/`haiku` ou id completo).
    pub model: Option<String>,
    pub permission_mode: PermissionMode,
    /// Permite trocar para `bypassPermissions` depois (`--allow-dangerously-skip-permissions`).
    /// Ligado automaticamente quando `permission_mode` já é bypass.
    pub allow_bypass: bool,
    /// `--effort low|medium|high|xhigh|max`.
    pub effort: Option<String>,
    /// `--thinking-display summarized|omitted|highlights`. Sem isso o CLI manda os
    /// `thinking_delta` com texto vazio (só contagem estimada de tokens).
    pub thinking_display: Option<String>,
    /// Argumentos extras repassados ao CLI (ex.: `["--setting-sources","project,local"]`).
    pub extra_args: Vec<String>,
    /// Variáveis de ambiente extras.
    pub env: Vec<(String, String)>,
    /// Grava todo o tráfego (stdin/stdout/stderr) num `.jsonl` (debug e fixtures de teste).
    pub record: Option<PathBuf>,
}

/// Evento vindo do CLI, já interpretado. Serializável para mandar à UI
/// (`{"kind":"text_delta","data":{...}}`).
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", content = "data", rename_all = "snake_case")]
pub enum EngineEvent {
    /// `system/init`: chega no começo de cada turno (sessão, modelo, ferramentas, slash commands).
    Init(InitInfo),
    /// Pedaço de texto do assistente (streaming). `index` = bloco de conteúdo da mensagem atual.
    TextDelta { index: u64, text: String, parent_tool_use_id: Option<String> },
    /// Pedaço de raciocínio (thinking) do assistente.
    ThinkingDelta { index: u64, text: String, parent_tool_use_id: Option<String> },
    /// Outros `stream_event` (message_start, content_block_start/stop, input_json_delta, message_delta...).
    Stream { event: Value, parent_tool_use_id: Option<String> },
    /// Mensagem `assistant` completa (texto, thinking ou tool_use; um bloco por mensagem).
    Assistant(Value),
    /// Mensagem `user` com `tool_result` (resultado de ferramenta; `tool_use_result` traz detalhes).
    ToolResult(Value),
    /// Outra mensagem `user` (replay, saída de comando local etc.).
    User(Value),
    /// Pedido de permissão (`can_use_tool`), inclusive AskUserQuestion e ExitPlanMode.
    PermissionRequest(PermissionRequest),
    /// O CLI cancelou um pedido de permissão pendente (ex.: após interrupt). Feche o diálogo.
    PermissionCancelled { request_id: String },
    /// Fim do turno.
    Result(ResultInfo),
    /// `rate_limit_event` (`rate_limit_info.status`, `resetsAt`, `rateLimitType`, `utilization`...).
    RateLimit(Value),
    /// Outras mensagens `system` (status, compact_boundary, hook_*, api_retry, task_*...).
    System { subtype: String, raw: Value },
    /// Linha do stderr do CLI.
    Stderr(String),
    /// Linha do stdout que não é JSON.
    NonJson(String),
    /// Mensagem de tipo desconhecido (ou control_request não suportado, já respondido com erro).
    Raw(Value),
    /// O processo terminou (código de saída, se houver). É sempre o último evento.
    Exited(Option<i32>),
}

#[derive(Debug, Default)]
struct State {
    session_id: Option<String>,
    model: Option<String>,
    permission_mode: Option<String>,
    init: Option<InitInfo>,
    initialize: Option<InitializeResponse>,
    stderr_tail: VecDeque<String>,
}

enum WriterMsg {
    Line(String),
    Close,
}

type CtrlResult = std::result::Result<Value, String>;

struct Inner {
    stdin_tx: mpsc::UnboundedSender<WriterMsg>,
    ctrl: Mutex<HashMap<String, oneshot::Sender<CtrlResult>>>,
    permissions: PendingPermissions,
    state: Mutex<State>,
    kill_tx: Mutex<Option<oneshot::Sender<()>>>,
    next_id: AtomicU64,
    alive: AtomicBool,
    pid: Option<u32>,
    recorder: Option<Recorder>,
}

/// Controle de uma conversa em andamento. Clonável (todos os clones falam com o mesmo processo).
/// Quando o último clone é solto, o stdin é fechado e o CLI encerra sozinho.
#[derive(Clone)]
pub struct EngineHandle {
    inner: Arc<Inner>,
    _guard: Arc<DropGuard>,
}

/// Só os handles seguram este guard (as tasks internas não), então o `Drop` dele
/// acontece quando a UI solta a conversa sem chamar `shutdown`.
struct DropGuard(mpsc::UnboundedSender<WriterMsg>);

impl Drop for DropGuard {
    fn drop(&mut self) {
        let _ = self.0.send(WriterMsg::Close);
    }
}

impl std::fmt::Debug for EngineHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EngineHandle").field("pid", &self.inner.pid).field("session_id", &self.session_id()).finish()
    }
}

/// Grava o tráfego como JSONL: `{"dir":"in"|"out","msg":{...}}` ou `{"dir":"err","text":"..."}`.
struct Recorder {
    file: Mutex<std::io::BufWriter<std::fs::File>>,
}

impl Recorder {
    fn new(path: &Path) -> Result<Self> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let f = std::fs::File::create(path).with_context(|| format!("criando {}", path.display()))?;
        Ok(Self { file: Mutex::new(std::io::BufWriter::new(f)) })
    }

    fn json(&self, dir: &str, line: &str) {
        let msg = serde_json::from_str::<Value>(line).unwrap_or_else(|_| Value::String(line.to_string()));
        self.write(json!({ "dir": dir, "msg": msg }));
    }

    fn text(&self, dir: &str, text: &str) {
        self.write(json!({ "dir": dir, "text": text }));
    }

    fn write(&self, v: Value) {
        let mut f = self.file.lock().unwrap();
        let _ = writeln!(f, "{v}");
        let _ = f.flush();
    }
}

/// Argumentos do CLI para estas opções (sem o executável).
pub fn build_args(opts: &SpawnOptions) -> Vec<String> {
    let mut a: Vec<String> = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--permission-prompt-tool",
        "stdio",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    a.push("--permission-mode".into());
    a.push(opts.permission_mode.as_str().into());
    if opts.allow_bypass || opts.permission_mode == PermissionMode::BypassPermissions {
        a.push("--allow-dangerously-skip-permissions".into());
    }
    if let Some(m) = &opts.model {
        a.push("--model".into());
        a.push(m.clone());
    }
    if let Some(e) = &opts.effort {
        a.push("--effort".into());
        a.push(e.clone());
    }
    if let Some(t) = &opts.thinking_display {
        a.push("--thinking-display".into());
        a.push(t.clone());
    }
    if let Some(r) = &opts.resume {
        a.push("--resume".into());
        a.push(r.clone());
        if opts.fork {
            a.push("--fork-session".into());
        }
    } else if let Some(id) = &opts.session_id {
        a.push("--session-id".into());
        a.push(id.clone());
    }
    a.extend(opts.extra_args.iter().cloned());
    a
}

/// Inicia o CLI da conta `acc` e espera o `initialize`.
pub async fn spawn(cfg: &Config, acc: &Account, opts: SpawnOptions) -> Result<(EngineHandle, mpsc::UnboundedReceiver<EngineEvent>)> {
    let exe = accounts::claude_exe(cfg)?;
    spawn_program(&exe, acc.env(), opts).await
}

/// Igual a [`spawn`], com o executável e o `CLAUDE_CONFIG_DIR` explícitos (`None` = conta padrão).
pub async fn spawn_program(
    program: &Path,
    config_dir_env: Option<(&str, String)>,
    opts: SpawnOptions,
) -> Result<(EngineHandle, mpsc::UnboundedReceiver<EngineEvent>)> {
    if !opts.cwd.is_dir() {
        bail!("pasta do projeto não existe: {}", opts.cwd.display());
    }
    let mut cmd = Command::new(program);
    cmd.args(build_args(&opts)).current_dir(&opts.cwd).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true);
    match config_dir_env {
        Some((k, v)) => {
            cmd.env(k, v);
        }
        None => {
            cmd.env_remove("CLAUDE_CONFIG_DIR");
        }
    }
    // Se o app for aberto de dentro de outro Claude Code, não herdar a marcação de sessão aninhada.
    cmd.env_remove("CLAUDECODE");
    cmd.env("CLAUDE_CODE_ENTRYPOINT", "sdk-rust");
    for (k, v) in &opts.env {
        cmd.env(k, v);
    }
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);

    let recorder = match &opts.record {
        Some(p) => Some(Recorder::new(p)?),
        None => None,
    };
    let mut child = cmd.spawn().with_context(|| format!("iniciando {}", program.display()))?;
    let stdin = child.stdin.take().context("sem stdin")?;
    let stdout = child.stdout.take().context("sem stdout")?;
    let stderr = child.stderr.take().context("sem stderr")?;

    let (stdin_tx, stdin_rx) = mpsc::unbounded_channel();
    let (ev_tx, ev_rx) = mpsc::unbounded_channel();
    let (kill_tx, kill_rx) = oneshot::channel();
    let inner = Arc::new(Inner {
        stdin_tx,
        ctrl: Mutex::new(HashMap::new()),
        permissions: PendingPermissions::default(),
        state: Mutex::new(State {
            session_id: opts.resume.clone().filter(|_| !opts.fork).or(opts.session_id.clone()),
            permission_mode: Some(opts.permission_mode.as_str().into()),
            model: opts.model.clone(),
            ..Default::default()
        }),
        kill_tx: Mutex::new(Some(kill_tx)),
        next_id: AtomicU64::new(1),
        alive: AtomicBool::new(true),
        pid: child.id(),
        recorder,
    });

    tokio::spawn(writer_task(stdin, stdin_rx));
    let out_task = tokio::spawn(stdout_task(inner.clone(), stdout, ev_tx.clone()));
    let err_task = tokio::spawn(stderr_task(inner.clone(), stderr, ev_tx.clone()));
    tokio::spawn(waiter_task(inner.clone(), child, kill_rx, out_task, err_task, ev_tx));

    let guard = Arc::new(DropGuard(inner.stdin_tx.clone()));
    let handle = EngineHandle { inner, _guard: guard };
    match handle.control_with_timeout(protocol::initialize_request(), INIT_TIMEOUT).await {
        Ok(resp) => {
            handle.inner.state.lock().unwrap().initialize = Some(InitializeResponse::from_value(&resp));
            Ok((handle, ev_rx))
        }
        Err(e) => {
            let tail = handle.stderr_tail().join("\n");
            handle.kill();
            Err(e.context(format!("initialize falhou. stderr:\n{tail}")))
        }
    }
}

async fn writer_task(mut stdin: tokio::process::ChildStdin, mut rx: mpsc::UnboundedReceiver<WriterMsg>) {
    while let Some(msg) = rx.recv().await {
        match msg {
            WriterMsg::Line(mut l) => {
                l.push('\n');
                if stdin.write_all(l.as_bytes()).await.is_err() || stdin.flush().await.is_err() {
                    break;
                }
            }
            WriterMsg::Close => break,
        }
    }
    // Soltar o stdin fecha o pipe: o CLI termina o turno atual e sai.
    let _ = stdin.shutdown().await;
}

/// Lê o stdout linha a linha sem limite de tamanho (transcrições e tool_results podem ter MBs).
async fn stdout_task(inner: Arc<Inner>, stdout: tokio::process::ChildStdout, ev: mpsc::UnboundedSender<EngineEvent>) {
    let mut reader = BufReader::with_capacity(1 << 16, stdout);
    let mut buf = Vec::with_capacity(1 << 16);
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let line = String::from_utf8_lossy(&buf);
        let line = line.trim_end_matches(['\n', '\r']).trim();
        if line.is_empty() {
            continue;
        }
        if let Some(r) = &inner.recorder {
            r.json("out", line);
        }
        match serde_json::from_str::<Value>(line) {
            Ok(v) => dispatch(&inner, Incoming::parse(v), &ev),
            Err(_) => {
                let _ = ev.send(EngineEvent::NonJson(line.to_string()));
            }
        }
        // Não guardar buffers gigantes depois de uma linha enorme.
        if buf.capacity() > (8 << 20) {
            buf = Vec::with_capacity(1 << 16);
        }
    }
}

async fn stderr_task(inner: Arc<Inner>, stderr: tokio::process::ChildStderr, ev: mpsc::UnboundedSender<EngineEvent>) {
    let mut reader = BufReader::new(stderr);
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match reader.read_until(b'\n', &mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let line = String::from_utf8_lossy(&buf).trim_end_matches(['\n', '\r']).to_string();
        if line.trim().is_empty() {
            continue;
        }
        if let Some(r) = &inner.recorder {
            r.text("err", &line);
        }
        {
            let mut st = inner.state.lock().unwrap();
            st.stderr_tail.push_back(line.clone());
            while st.stderr_tail.len() > STDERR_TAIL {
                st.stderr_tail.pop_front();
            }
        }
        let _ = ev.send(EngineEvent::Stderr(line));
    }
}

async fn waiter_task(
    inner: Arc<Inner>,
    mut child: tokio::process::Child,
    kill_rx: oneshot::Receiver<()>,
    out_task: tokio::task::JoinHandle<()>,
    err_task: tokio::task::JoinHandle<()>,
    ev: mpsc::UnboundedSender<EngineEvent>,
) {
    let status = tokio::select! {
        s = child.wait() => s.ok(),
        _ = kill_rx => {
            let _ = child.start_kill();
            child.wait().await.ok()
        }
    };
    // Esvaziar stdout/stderr antes de anunciar a saída, para não perder o último `result`.
    let _ = tokio::time::timeout(Duration::from_secs(5), out_task).await;
    let _ = tokio::time::timeout(Duration::from_secs(2), err_task).await;
    inner.alive.store(false, Ordering::SeqCst);
    for (_, tx) in inner.ctrl.lock().unwrap().drain() {
        let _ = tx.send(Err("o processo do CLI terminou".into()));
    }
    for p in inner.permissions.clear() {
        let _ = ev.send(EngineEvent::PermissionCancelled { request_id: p.request_id });
    }
    let _ = ev.send(EngineEvent::Exited(status.and_then(|s| s.code())));
}

/// Converte uma mensagem do stdout no evento correspondente, sem efeitos colaterais.
/// `None` para o que não vira evento (respostas a pedidos nossos e keep_alive).
/// Usado pelo leitor do processo e pelos testes que reproduzem as fixtures gravadas.
pub fn to_event(msg: Incoming) -> Option<EngineEvent> {
    Some(match msg {
        Incoming::System { subtype, raw } if subtype == "init" => EngineEvent::Init(InitInfo::from_value(&raw)),
        Incoming::System { subtype, raw } => EngineEvent::System { subtype, raw },
        Incoming::StreamEvent { event, parent_tool_use_id, .. } => match protocol::stream_delta(&event) {
            Some(StreamDelta::Text { index, text }) => EngineEvent::TextDelta { index, text, parent_tool_use_id },
            Some(StreamDelta::Thinking { index, text }) => EngineEvent::ThinkingDelta { index, text, parent_tool_use_id },
            None => EngineEvent::Stream { event, parent_tool_use_id },
        },
        Incoming::Assistant(v) => EngineEvent::Assistant(v),
        Incoming::User(v) if protocol::has_tool_result(&v) => EngineEvent::ToolResult(v),
        Incoming::User(v) => EngineEvent::User(v),
        Incoming::Result(v) => EngineEvent::Result(ResultInfo::from_value(&v)),
        Incoming::RateLimit(v) => EngineEvent::RateLimit(v),
        Incoming::ControlRequest { request_id, subtype, request, .. } if subtype == "can_use_tool" => {
            EngineEvent::PermissionRequest(PermissionRequest::from_request(&request_id, &request))
        }
        Incoming::ControlRequest { raw, .. } => EngineEvent::Raw(raw),
        Incoming::ControlCancel { request_id, .. } => EngineEvent::PermissionCancelled { request_id },
        Incoming::ControlResponse { .. } | Incoming::KeepAlive => return None,
        Incoming::Other(v) => EngineEvent::Raw(v),
    })
}

/// Efeitos colaterais de cada mensagem (estado, pendências, respostas automáticas) + envio do evento.
fn dispatch(inner: &Arc<Inner>, msg: Incoming, ev: &mpsc::UnboundedSender<EngineEvent>) {
    // Qualquer mensagem com session_id atualiza a sessão atual (útil com --fork-session).
    let raw = match &msg {
        Incoming::System { raw, .. } | Incoming::Assistant(raw) | Incoming::User(raw) | Incoming::Result(raw) => Some(raw),
        _ => None,
    };
    if let Some(id) = raw.and_then(|v| v.get("session_id")).and_then(Value::as_str).filter(|s| !s.is_empty()) {
        inner.state.lock().unwrap().session_id = Some(id.to_string());
    }
    match &msg {
        Incoming::System { raw, .. } => {
            if let Some(m) = raw.get("permissionMode").and_then(Value::as_str) {
                inner.state.lock().unwrap().permission_mode = Some(m.to_string());
            }
        }
        Incoming::ControlResponse { request_id, ok, response, error, .. } => {
            if let Some(tx) = inner.ctrl.lock().unwrap().remove(request_id) {
                let _ = tx.send(if *ok { Ok(response.clone()) } else { Err(error.clone().unwrap_or_else(|| "erro desconhecido".into())) });
            }
            return;
        }
        Incoming::ControlCancel { request_id, .. } => {
            // Só avisa a UI se o pedido ainda estava pendente.
            if inner.permissions.take(request_id).is_none() {
                return;
            }
        }
        Incoming::ControlRequest { request_id, subtype, .. } if subtype != "can_use_tool" => {
            // Hooks/MCP do SDK não são usados pelo app: responder erro para o CLI não travar.
            let resp = protocol::control_response_error(request_id, &format!("subtipo não suportado pelo Tandem: {subtype}"));
            let _ = write_value(inner, &resp);
        }
        _ => {}
    }
    let Some(event) = to_event(msg) else { return };
    match &event {
        EngineEvent::Init(info) => {
            let mut st = inner.state.lock().unwrap();
            st.model = Some(info.model.clone());
            st.permission_mode = Some(info.permission_mode.clone());
            st.init = Some(info.clone());
        }
        EngineEvent::PermissionRequest(req) => inner.permissions.insert(req.clone()),
        _ => {}
    }
    let _ = ev.send(event);
}

fn write_value(inner: &Inner, v: &Value) -> Result<()> {
    if !inner.alive.load(Ordering::SeqCst) {
        bail!("o processo do CLI não está rodando");
    }
    let line = serde_json::to_string(v)?;
    if let Some(r) = &inner.recorder {
        r.json("in", &line);
    }
    inner.stdin_tx.send(WriterMsg::Line(line)).map_err(|_| anyhow!("stdin do CLI fechado"))
}

impl EngineHandle {
    /// Envia uma mensagem do usuário. Slash commands (`/compact`, `/context`, skills) vão como texto.
    /// Pode ser chamada durante um turno: o CLI enfileira e processa depois.
    pub fn send_user(&self, text: &str, images: &[ImageInput]) -> Result<()> {
        write_value(&self.inner, &protocol::user_message(text, images))
    }

    /// Envia uma linha JSON qualquer (escape para recursos ainda não mapeados).
    pub fn send_raw(&self, v: &Value) -> Result<()> {
        write_value(&self.inner, v)
    }

    /// Responde um [`EngineEvent::PermissionRequest`].
    pub fn respond_permission(&self, request_id: &str, decision: PermissionDecision) -> Result<()> {
        let req =
            self.inner.permissions.take(request_id).ok_or_else(|| anyhow!("pedido de permissão desconhecido ou já respondido: {request_id}"))?;
        let body = decision.to_response(&req);
        write_value(&self.inner, &protocol::control_response_success(request_id, body))
    }

    /// Pedidos de permissão ainda sem resposta (para reabrir diálogos ao trocar de aba).
    pub fn pending_permissions(&self) -> Vec<PermissionRequest> {
        self.inner.permissions.list()
    }

    /// Manda um `control_request` e espera a resposta (`response.response`).
    pub async fn control(&self, request: Value) -> Result<Value> {
        self.control_with_timeout(request, CONTROL_TIMEOUT).await
    }

    async fn control_with_timeout(&self, request: Value, timeout: Duration) -> Result<Value> {
        let id = format!("duo-{}", self.inner.next_id.fetch_add(1, Ordering::SeqCst));
        let subtype = request.get("subtype").and_then(Value::as_str).unwrap_or("?").to_string();
        let (tx, rx) = oneshot::channel();
        self.inner.ctrl.lock().unwrap().insert(id.clone(), tx);
        if let Err(e) = write_value(&self.inner, &protocol::control_request(&id, request)) {
            self.inner.ctrl.lock().unwrap().remove(&id);
            return Err(e);
        }
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(Ok(v))) => Ok(v),
            Ok(Ok(Err(e))) => bail!("{subtype}: {e}"),
            Ok(Err(_)) => bail!("{subtype}: o processo do CLI terminou"),
            Err(_) => {
                self.inner.ctrl.lock().unwrap().remove(&id);
                bail!("{subtype}: sem resposta em {}s", timeout.as_secs())
            }
        }
    }

    /// Interrompe o turno atual (Esc). O turno termina com um `Result` de erro
    /// e pedidos de permissão pendentes são cancelados pelo CLI.
    pub async fn interrupt(&self) -> Result<()> {
        self.control(json!({ "subtype": "interrupt" })).await.map(|_| ())
    }

    /// Troca o modo de permissão da sessão em andamento.
    pub async fn set_permission_mode(&self, mode: PermissionMode) -> Result<()> {
        self.control(json!({ "subtype": "set_permission_mode", "mode": mode.as_str() })).await?;
        self.inner.state.lock().unwrap().permission_mode = Some(mode.as_str().into());
        Ok(())
    }

    /// Troca o modelo (vale a partir do próximo pedido à API). `None` volta ao padrão da conta.
    pub async fn set_model(&self, model: Option<&str>) -> Result<()> {
        self.control(json!({ "subtype": "set_model", "model": model })).await?;
        self.inner.state.lock().unwrap().model = model.map(String::from);
        Ok(())
    }

    /// Troca o esforço na sessão (`apply_flag_settings{effortLevel}`). `None` volta ao padrão do modelo.
    pub async fn set_effort(&self, effort: Option<&str>) -> Result<()> {
        self.control(json!({ "subtype": "apply_flag_settings", "settings": { "effortLevel": effort } })).await.map(|_| ())
    }

    /// Session id atual (do `init`/`result`; com `resume` sem fork já vem preenchido).
    pub fn session_id(&self) -> Option<String> {
        self.inner.state.lock().unwrap().session_id.clone()
    }

    /// Modelo conhecido mais recente (init ou set_model).
    pub fn model(&self) -> Option<String> {
        self.inner.state.lock().unwrap().model.clone()
    }

    /// Modo de permissão conhecido mais recente (init, status ou set_permission_mode).
    pub fn permission_mode(&self) -> Option<String> {
        self.inner.state.lock().unwrap().permission_mode.clone()
    }

    /// Último `system/init` recebido.
    pub fn init_info(&self) -> Option<InitInfo> {
        self.inner.state.lock().unwrap().init.clone()
    }

    /// Resposta do `initialize` (comandos com descrição, modelos, conta).
    pub fn initialize_response(&self) -> Option<InitializeResponse> {
        self.inner.state.lock().unwrap().initialize.clone()
    }

    /// Últimas linhas do stderr.
    pub fn stderr_tail(&self) -> Vec<String> {
        self.inner.state.lock().unwrap().stderr_tail.iter().cloned().collect()
    }

    pub fn pid(&self) -> Option<u32> {
        self.inner.pid
    }

    pub fn is_alive(&self) -> bool {
        self.inner.alive.load(Ordering::SeqCst)
    }

    /// Fecha o stdin: o CLI termina o que estiver fazendo e sai (gera `Exited`).
    pub fn close_stdin(&self) {
        let _ = self.inner.stdin_tx.send(WriterMsg::Close);
    }

    /// Mata o processo na hora.
    pub fn kill(&self) {
        if let Some(tx) = self.inner.kill_tx.lock().unwrap().take() {
            let _ = tx.send(());
        }
    }

    /// Fecha o stdin e espera até `grace`; se não sair, mata.
    pub async fn shutdown(&self, grace: Duration) {
        self.close_stdin();
        let deadline = tokio::time::Instant::now() + grace;
        while self.is_alive() && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        if self.is_alive() {
            self.kill();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn args() {
        let o = SpawnOptions {
            cwd: ".".into(),
            resume: Some("abc".into()),
            fork: true,
            model: Some("haiku".into()),
            permission_mode: PermissionMode::Plan,
            effort: Some("low".into()),
            ..Default::default()
        };
        let a = build_args(&o).join(" ");
        assert!(a.starts_with("-p --input-format stream-json --output-format stream-json --verbose --include-partial-messages"));
        assert!(a.contains("--permission-prompt-tool stdio"));
        assert!(a.contains("--permission-mode plan"));
        assert!(a.contains("--model haiku"));
        assert!(a.contains("--effort low"));
        assert!(a.contains("--resume abc --fork-session"));
        assert!(!a.contains("--allow-dangerously-skip-permissions"));
        let b = SpawnOptions { permission_mode: PermissionMode::BypassPermissions, ..Default::default() };
        assert!(build_args(&b).contains(&"--allow-dangerously-skip-permissions".to_string()));
    }
}
