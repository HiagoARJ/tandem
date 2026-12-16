//! Banco SQLite do app (`%APPDATA%\Tandem\state.db`): índice de consumo, snapshots de
//! limites, totais oficiais das conversas e metadados de UI. As transcrições continuam
//! sendo a fonte da verdade — o banco é só um cache reconstruível.
//!
//! ## Versão do índice
//! `INDEX_VERSION` sobe toda vez que a **lógica de atribuição ou o esquema das tabelas de
//! índice** muda. Ao abrir, se o número gravado em `meta` for diferente, as tabelas de índice
//! são apagadas e tudo é reindexado na próxima passada — o usuário não precisa apagar nada.
//! Tabelas que não dependem da lógica (snapshots de limite, títulos, alertas) sobrevivem.

use anyhow::Result;
use rusqlite::{params, Connection, OptionalExtension};
use std::collections::HashMap;
use std::path::Path;

pub struct Store {
    pub conn: Connection,
}

/// Versão da lógica de indexação/atribuição. **Suba ao mudar o esquema das tabelas de
/// índice ou a forma de decidir o dono de um evento.**
///
/// - 1: esquema original (atribuição por pasta, PK `(account, key)`).
/// - 2: atribuição por `session-owner`/`credential_org`, dedup por sessão, `cost-state`.
pub const INDEX_VERSION: i64 = 2;

/// Tabelas reconstruíveis a partir das transcrições (apagadas quando a versão muda).
const INDEX_TABLES: [&str; 5] = ["usage_events", "tool_uses", "files", "session_costs", "limit_hits"];

/// Esquema base. Tudo `IF NOT EXISTS`: a migração de verdade é por [`INDEX_VERSION`].
const SCHEMA: &str = r#"
PRAGMA journal_mode = WAL;
PRAGMA synchronous = NORMAL;

CREATE TABLE IF NOT EXISTS meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);

-- Leitura incremental: offset já lido de cada arquivo e o estado de atribuição naquele ponto
-- (o dono vale "da linha `session-owner` para frente", então ao continuar de um offset é
-- preciso saber qual dono estava valendo).
CREATE TABLE IF NOT EXISTS files (
    account TEXT NOT NULL, path TEXT NOT NULL, size INTEGER NOT NULL, mtime INTEGER NOT NULL,
    offset INTEGER NOT NULL,
    own_acct TEXT NOT NULL DEFAULT '', own_org TEXT NOT NULL DEFAULT '', own_via TEXT NOT NULL DEFAULT 'folder',
    PRIMARY KEY (account, path)
);

-- Uma chamada à API. A chave é (conversa, mensagem): a mesma conversa copiada em duas pastas
-- de conta cai na MESMA linha, então nada conta duas vezes nem se perde.
--   dedup     = sessionId (ou "<sessionId>/<subagente>")
--   key       = "<id da mensagem>:<requestId>"
--   account   = pasta de conta onde o arquivo foi achado (procedência, não dono)
--   own_acct/own_org = identidade que realmente rodou ('' = desconhecida)
--   via       = 'owner' | 'org' | 'folder' (como o dono foi decidido)
--   score     = (dono declarado ? 1 : 0) * 1e12 + tokens processados; quem tem score maior
--               vence o conflito entre cópias e entre linhas de streaming da mesma mensagem.
CREATE TABLE IF NOT EXISTS usage_events (
    dedup TEXT NOT NULL, key TEXT NOT NULL, account TEXT NOT NULL, file TEXT NOT NULL,
    session TEXT, cwd TEXT, model TEXT, ts INTEGER NOT NULL,
    own_acct TEXT NOT NULL DEFAULT '', own_org TEXT NOT NULL DEFAULT '', via TEXT NOT NULL DEFAULT 'folder',
    input INTEGER NOT NULL, output INTEGER NOT NULL, thinking INTEGER NOT NULL,
    cache_w5m INTEGER NOT NULL, cache_w1h INTEGER NOT NULL, cache_read INTEGER NOT NULL,
    web_search INTEGER NOT NULL, web_fetch INTEGER NOT NULL, sidechain INTEGER NOT NULL DEFAULT 0,
    score INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (dedup, key)
);
CREATE INDEX IF NOT EXISTS usage_ts ON usage_events(ts);
CREATE INDEX IF NOT EXISTS usage_session ON usage_events(session);

CREATE TABLE IF NOT EXISTS tool_uses (
    dedup TEXT NOT NULL, id TEXT NOT NULL, account TEXT NOT NULL, file TEXT NOT NULL,
    session TEXT, cwd TEXT, ts INTEGER NOT NULL, name TEXT NOT NULL,
    own_acct TEXT NOT NULL DEFAULT '', own_org TEXT NOT NULL DEFAULT '', via TEXT NOT NULL DEFAULT 'folder',
    PRIMARY KEY (dedup, id)
);

-- Totais oficiais que o próprio CLI grava na linha `cost-state` (cumulativos por conversa).
-- Servem de conferência e de custo real, no lugar da estimativa por tabela de preços.
CREATE TABLE IF NOT EXISTS session_costs (
    session TEXT NOT NULL, model TEXT NOT NULL, account TEXT NOT NULL, ts INTEGER NOT NULL,
    input INTEGER NOT NULL, output INTEGER NOT NULL, thinking INTEGER NOT NULL,
    cache_read INTEGER NOT NULL, cache_w5m INTEGER NOT NULL, cache_w1h INTEGER NOT NULL,
    cache_create INTEGER NOT NULL, web_search INTEGER NOT NULL,
    cost_usd REAL NOT NULL, session_usd REAL NOT NULL,
    PRIMARY KEY (session, model)
);

-- "You've hit your 5-hour limit — resets 11:10am": janela que chegou a 100% e o reset real
-- que a própria API informou. É o que ancora os blocos de 5h do histórico.
-- `account` entra na chave de propósito: quando a transcrição não diz de quem era a janela
-- (`own_*` vazios), duas pastas de conta precisam virar duas linhas, senão a ambiguidade
-- desapareceria e a reconciliação acharia que a janela era de uma conta só.
CREATE TABLE IF NOT EXISTS limit_hits (
    kind TEXT NOT NULL, resets_at INTEGER NOT NULL, own_acct TEXT NOT NULL DEFAULT '',
    own_org TEXT NOT NULL DEFAULT '', account TEXT NOT NULL, ts INTEGER NOT NULL,
    PRIMARY KEY (kind, resets_at, own_acct, own_org, account)
);

-- Plano emprestado: trechos de uma conversa que o Tandem rodou com a credencial de OUTRA conta
-- (a conversa fica na pasta dela, mas quem pagou foi a outra). O CLI não registra no transcript
-- de quem era a credencial, então quem guarda é o app. NÃO é tabela de índice: não dá para
-- reconstruir a partir das transcrições, por isso sobrevive à troca de INDEX_VERSION.
-- `own_*` = identidade de quem pagou; `to_ts` NULL = ainda aberto. Tempos em segundos.
CREATE TABLE IF NOT EXISTS borrowed_plans (
    session TEXT NOT NULL, own_acct TEXT NOT NULL, own_org TEXT NOT NULL,
    from_ts INTEGER NOT NULL, to_ts INTEGER, PRIMARY KEY (session, from_ts)
);

CREATE TABLE IF NOT EXISTS limit_snapshots (
    account TEXT NOT NULL, fetched_ms INTEGER NOT NULL, kind TEXT NOT NULL,
    percent REAL NOT NULL, resets_at TEXT, source TEXT, PRIMARY KEY (account, fetched_ms, kind)
);
CREATE TABLE IF NOT EXISTS session_meta (
    path TEXT PRIMARY KEY, size INTEGER NOT NULL, mtime INTEGER NOT NULL, json TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS session_ui (
    account TEXT NOT NULL, session TEXT NOT NULL, title TEXT, pinned INTEGER NOT NULL DEFAULT 0,
    archived INTEGER NOT NULL DEFAULT 0, PRIMARY KEY (account, session)
);
CREATE TABLE IF NOT EXISTS alerts_sent (
    account TEXT NOT NULL, kind TEXT NOT NULL, resets_at TEXT NOT NULL, threshold INTEGER NOT NULL,
    PRIMARY KEY (account, kind, resets_at, threshold)
);
-- Preferências do módulo de métricas (ficam aqui, não no config.toml).
CREATE TABLE IF NOT EXISTS metrics_prefs (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS notify_prefs (kind TEXT PRIMARY KEY, enabled INTEGER NOT NULL);
"#;

/// Estado de leitura de um arquivo: até onde já foi lido e qual dono valia nesse ponto.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct FileState {
    pub size: i64,
    pub mtime: i64,
    pub offset: i64,
    /// `accountUuid` do dono em vigor no offset (`""` = desconhecido).
    pub own_acct: String,
    pub own_org: String,
    /// `owner` | `org` | `folder`.
    pub own_via: String,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        Self::init(Connection::open(path)?)
    }

    pub fn open_default() -> Result<Self> {
        Self::open(&crate::config::app_dir().join("state.db"))
    }

    pub fn memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        let s = Self { conn };
        s.conn.execute_batch(SCHEMA)?;
        s.add_missing_columns()?;
        s.ensure_index_version()?;
        Ok(s)
    }

    /// Colunas acrescentadas depois do esquema original, em tabelas que **sobrevivem** à troca
    /// de [`INDEX_VERSION`] (por isso não dá para resolver subindo a versão: o histórico de
    /// limites não é reconstruível a partir das transcrições, e apagá-lo perderia dado real).
    ///
    /// - `limit_snapshots.source`: de onde veio cada medição (`cache` = cache do CLI no
    ///   `.claude.json`, `live` = `rate_limit_event`). Linhas antigas ficam `NULL`, que a
    ///   leitura trata como `cache` — o rótulo conservador, que não promete frescor.
    fn add_missing_columns(&self) -> Result<()> {
        let has: bool = self.conn.prepare("SELECT 1 FROM pragma_table_info('limit_snapshots') WHERE name = 'source'")?.exists([])?;
        if !has {
            self.conn.execute_batch("ALTER TABLE limit_snapshots ADD COLUMN source TEXT;")?;
        }
        Ok(())
    }

    /// Versão do índice gravada no banco (0 = banco antigo, sem `meta`).
    pub fn index_version(&self) -> i64 {
        self.get_meta("index_version").ok().flatten().and_then(|v| v.parse().ok()).unwrap_or(0)
    }

    /// Se a lógica de indexação mudou, zera o que foi derivado das transcrições.
    /// Devolve `true` quando apagou algo (ou seja, vai reindexar tudo).
    fn ensure_index_version(&self) -> Result<bool> {
        if self.index_version() == INDEX_VERSION {
            return Ok(false);
        }
        self.reset_index()?;
        Ok(true)
    }

    /// Apaga o índice derivado das transcrições e marca a versão atual.
    pub fn reset_index(&self) -> Result<()> {
        for t in INDEX_TABLES {
            self.conn.execute_batch(&format!("DROP TABLE IF EXISTS {t};"))?;
        }
        self.conn.execute_batch(SCHEMA)?;
        self.set_meta("index_version", &INDEX_VERSION.to_string())?;
        Ok(())
    }

    /// Abre um trecho de plano emprestado em `session` a partir de `from_ts`, pago pela
    /// identidade `(acct, org)`. Fecha antes qualquer trecho que tenha ficado aberto (app
    /// encerrado à força), para dois trechos nunca se sobreporem.
    pub fn open_borrow(&self, session: &str, acct: &str, org: &str, from_ts: i64) -> Result<()> {
        self.close_borrow(session, from_ts)?;
        self.conn.execute(
            "INSERT OR REPLACE INTO borrowed_plans(session, own_acct, own_org, from_ts, to_ts) VALUES (?1, ?2, ?3, ?4, NULL)",
            params![session, acct, org, from_ts],
        )?;
        Ok(())
    }

    /// Fecha o trecho aberto de `session` (se houver) em `to_ts`.
    pub fn close_borrow(&self, session: &str, to_ts: i64) -> Result<()> {
        self.conn.execute("UPDATE borrowed_plans SET to_ts = ?2 WHERE session = ?1 AND to_ts IS NULL", params![session, to_ts])?;
        Ok(())
    }

    /// Todos os trechos de plano emprestado, por conversa: `(acct, org, de, até)`, com `até`
    /// = `i64::MAX` enquanto aberto.
    pub fn borrows(&self) -> Result<HashMap<String, Vec<(String, String, i64, i64)>>> {
        let mut st = self.conn.prepare_cached("SELECT session, own_acct, own_org, from_ts, to_ts FROM borrowed_plans")?;
        let mut out: HashMap<String, Vec<(String, String, i64, i64)>> = HashMap::new();
        for r in st.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, i64>(3)?, r.get::<_, Option<i64>>(4)?))
        })? {
            let (s, a, o, de, ate) = r?;
            out.entry(s).or_default().push((a, o, de, ate.unwrap_or(i64::MAX)));
        }
        Ok(out)
    }

    pub fn get_meta(&self, key: &str) -> Result<Option<String>> {
        Ok(self.conn.query_row("SELECT value FROM meta WHERE key=?1", params![key], |r| r.get(0)).optional()?)
    }

    pub fn set_meta(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute("INSERT INTO meta(key, value) VALUES (?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value", params![key, value])?;
        Ok(())
    }

    /// Preferência do módulo de métricas (tabela `metrics_prefs`).
    pub fn get_pref(&self, key: &str) -> Result<Option<String>> {
        Ok(self.conn.query_row("SELECT value FROM metrics_prefs WHERE key=?1", params![key], |r| r.get(0)).optional()?)
    }

    pub fn set_pref(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO metrics_prefs(key, value) VALUES (?1,?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn file_state(&self, account: &str, path: &str) -> Result<Option<FileState>> {
        Ok(self
            .conn
            .query_row(
                "SELECT size, mtime, offset, own_acct, own_org, own_via FROM files WHERE account=?1 AND path=?2",
                params![account, path],
                |r| {
                    Ok(FileState {
                        size: r.get(0)?,
                        mtime: r.get(1)?,
                        offset: r.get(2)?,
                        own_acct: r.get(3)?,
                        own_org: r.get(4)?,
                        own_via: r.get(5)?,
                    })
                },
            )
            .optional()?)
    }

    pub fn set_file_state(&self, account: &str, path: &str, st: &FileState) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO files(account, path, size, mtime, offset, own_acct, own_org, own_via)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![account, path, st.size, st.mtime, st.offset, st.own_acct, st.own_org, st.own_via],
        )?;
        Ok(())
    }

    /// Arquivo encolheu/foi reescrito: apaga o que veio dele para reindexar do zero.
    ///
    /// Como um evento é compartilhado entre as cópias da mesma conversa (`dedup`), apagar só
    /// o que tem `file = path` deixaria furos: a linha podia ter vindo da cópia de outra
    /// conta. Então sai **a conversa inteira** e o estado de leitura de **todas** as cópias
    /// dela, para cada uma ser lida de novo (nesta passada ou na seguinte).
    pub fn forget_file(&self, account: &str, path: &str, dedup: &str) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM files WHERE (account, path) IN (SELECT account, file FROM usage_events WHERE dedup=?1)", params![dedup])?;
        tx.execute("DELETE FROM usage_events WHERE dedup=?1", params![dedup])?;
        tx.execute("DELETE FROM tool_uses WHERE dedup=?1", params![dedup])?;
        tx.execute("DELETE FROM files WHERE account=?1 AND path=?2", params![account, path])?;
        tx.commit()?;
        Ok(())
    }

    pub fn cached_meta(&self, path: &str, size: i64, mtime: i64) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT json FROM session_meta WHERE path=?1 AND size=?2 AND mtime=?3", params![path, size, mtime], |r| r.get(0))
            .optional()?)
    }

    pub fn put_meta(&self, path: &str, size: i64, mtime: i64, json: &str) -> Result<()> {
        self.conn.execute("INSERT OR REPLACE INTO session_meta(path, size, mtime, json) VALUES (?1,?2,?3,?4)", params![path, size, mtime, json])?;
        Ok(())
    }

    /// Marca um alerta como enviado. Devolve `true` se for a primeira vez.
    pub fn mark_alert(&self, account: &str, kind: &str, resets_at: &str, threshold: u8) -> Result<bool> {
        let n = self.conn.execute(
            "INSERT OR IGNORE INTO alerts_sent(account, kind, resets_at, threshold) VALUES (?1,?2,?3,?4)",
            params![account, kind, resets_at, threshold],
        )?;
        Ok(n == 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_version_forces_reindex() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("state.db");
        {
            let s = Store::open(&p).unwrap();
            assert_eq!(s.index_version(), INDEX_VERSION);
            s.conn
                .execute(
                    "INSERT INTO usage_events(dedup,key,account,file,ts,input,output,thinking,cache_w5m,cache_w1h,cache_read,
                      web_search,web_fetch,score) VALUES ('s','k','a','f',1,1,1,0,0,0,0,0,0,0)",
                    [],
                )
                .unwrap();
            // Snapshots de limite não dependem da atribuição: têm de sobreviver.
            s.conn.execute("INSERT INTO limit_snapshots(account,fetched_ms,kind,percent) VALUES ('a',1,'five_hour',10)", []).unwrap();
            s.set_meta("index_version", "1").unwrap();
        }
        let s = Store::open(&p).unwrap();
        let events: i64 = s.conn.query_row("SELECT count(*) FROM usage_events", [], |r| r.get(0)).unwrap();
        let snaps: i64 = s.conn.query_row("SELECT count(*) FROM limit_snapshots", [], |r| r.get(0)).unwrap();
        assert_eq!((events, snaps), (0, 1), "o índice é apagado, o histórico de limites fica");
        assert_eq!(s.index_version(), INDEX_VERSION);
    }

    #[test]
    fn file_state_keeps_owner() {
        let s = Store::memory().unwrap();
        let st = FileState { size: 10, mtime: 20, offset: 5, own_acct: "a".into(), own_org: "o".into(), own_via: "owner".into() };
        s.set_file_state("pessoal", "f.jsonl", &st).unwrap();
        assert_eq!(s.file_state("pessoal", "f.jsonl").unwrap().unwrap(), st);
        assert!(s.file_state("trabalho", "f.jsonl").unwrap().is_none());
    }

    #[test]
    fn prefs_roundtrip() {
        let s = Store::memory().unwrap();
        assert!(s.get_pref("x").unwrap().is_none());
        s.set_pref("x", "1").unwrap();
        s.set_pref("x", "2").unwrap();
        assert_eq!(s.get_pref("x").unwrap().as_deref(), Some("2"));
    }
}
