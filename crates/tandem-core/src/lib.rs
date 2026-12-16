//! Núcleo do Tandem: contas (uma por `CLAUDE_CONFIG_DIR`), projetos, conversas,
//! migração de histórico e métricas de consumo. Usado pela CLI `tandem` e pelo app Tauri.

pub mod accounts;
pub mod config;
pub mod engine;
pub mod metrics;
pub mod migrate;
pub mod paths;
pub mod sessions;
pub mod store;
