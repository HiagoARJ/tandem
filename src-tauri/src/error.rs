//! Erro dos comandos Tauri. Vai para o JS como **string** (a mensagem com a cadeia de causas),
//! que é o que a promessa do `invoke` rejeita.

use serde::{Serialize, Serializer};

#[derive(Debug)]
pub struct CmdError(pub String);

/// Resultado padrão dos comandos.
pub type CmdResult<T> = Result<T, CmdError>;

/// Qualquer erro convertível em `anyhow::Error` vira `CmdError` com `?`.
/// (`CmdError` não implementa `std::error::Error` de propósito, para não conflitar com este `From`.)
impl<E: Into<anyhow::Error>> From<E> for CmdError {
    fn from(e: E) -> Self {
        CmdError(format!("{:#}", e.into()))
    }
}

impl Serialize for CmdError {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.0)
    }
}

/// Atalho: `return Err(fail("mensagem"))`.
pub fn fail(msg: impl Into<String>) -> CmdError {
    CmdError(msg.into())
}
