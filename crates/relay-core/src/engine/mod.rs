//! Motor de chat: um processo `claude.exe` (CLI oficial) por conversa, em modo headless
//! com `stream-json` e o protocolo de controle do Claude Agent SDK.
//!
//! - [`protocol`]: tipos das mensagens de entrada e saída.
//! - [`process`]: spawn do CLI, leitura/escrita assíncrona e [`EngineHandle`].
//! - [`permissions`]: decisões de permissão (allow/deny, "sempre", AskUserQuestion, ExitPlanMode).

pub mod permissions;
pub mod process;
pub mod protocol;

pub use permissions::{PendingPermissions, PermissionDecision};
pub use process::{build_args, spawn, spawn_program, to_event, EngineEvent, EngineHandle, SpawnOptions};
pub use protocol::{
    ImageInput, Incoming, InitInfo, InitializeResponse, ModelInfo, PermissionMode, PermissionRequest, ResultInfo, SlashCommand, Usage,
};
