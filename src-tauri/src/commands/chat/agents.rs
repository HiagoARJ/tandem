//! Mapa de agentes de uma conversa: a conversa (raiz) e os sub-agentes que ela disparou, com
//! duração, tokens e modelo de cada um, lidos do disco.
//!
//! ## Onde mora o dado (formato real, conferido no disco)
//! O CLI grava cada sub-agente em `<sessão>/subagents/agent-<id>.jsonl`, com um
//! `agent-<id>.meta.json` ao lado:
//!
//! ```json
//! {"agentType":"Explore","description":"…","toolUseId":"toolu_…","spawnDepth":1,
//!  "parentAgentId":"a4c4…","finished":true, …}
//! ```
//!
//! - `toolUseId` liga o sub-agente à chamada `Agent`/`Task` que o criou;
//! - **`parentAgentId` + `spawnDepth`** dizem quem é filho de quem. Sub-agente de sub-agente
//!   existe de verdade (achei `spawnDepth: 2` nesta máquina), e mora na MESMA pasta plana — a
//!   árvore se monta pelo `parentAgentId`, não pela estrutura de pastas.
//!
//! ## Tokens: deduplicar por `message.id`
//! O streaming grava VÁRIAS linhas `assistant` para a mesma mensagem, cada uma com o `usage`
//! acumulado até ali. Somar todas as linhas infla o total (medi: 14 linhas para 10 mensagens num
//! sub-agente real, 40% a mais). Conta só a ÚLTIMA linha de cada `message.id` — a mesma regra que
//! o indexador de métricas usa.

use super::checked_session_path;
use crate::state;
use serde::Serialize;
use serde_json::Value;
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::path::Path;

/// Tokens de um agente (soma das mensagens, deduplicada por `message.id`).
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Tokens {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
}

impl Tokens {
    fn somar(&mut self, u: &Value) {
        let n = |k: &str| u.get(k).and_then(Value::as_u64).unwrap_or(0);
        self.input += n("input_tokens");
        self.output += n("output_tokens");
        self.cache_read += n("cache_read_input_tokens");
        self.cache_write += n("cache_creation_input_tokens");
    }
}

/// Um sub-agente no mapa.
#[derive(Debug, Clone, Serialize)]
pub struct AgentNode {
    pub agent_id: String,
    /// Chamada `Agent`/`Task` que o criou (na conversa principal ou na transcrição do pai).
    pub tool_use_id: String,
    /// `agentId` do sub-agente pai; `None` = filho direto da conversa.
    pub parent_agent_id: Option<String>,
    /// 1 = filho da conversa, 2 = neto, …
    pub depth: u32,
    pub agent_type: String,
    pub description: String,
    /// Modelo da última mensagem do sub-agente.
    pub model: Option<String>,
    /// ISO 8601 da primeira e da última linha.
    pub started: Option<String>,
    pub ended: Option<String>,
    pub duration_ms: Option<u64>,
    pub tokens: Tokens,
    /// Mensagens do assistente (já deduplicadas).
    pub messages: u32,
    /// Chamadas de ferramenta que o sub-agente fez.
    pub tool_calls: u32,
    pub finished: bool,
    /// Caminho do `.jsonl` (para abrir a transcrição).
    pub path: String,
}

/// A conversa, raiz do mapa.
#[derive(Debug, Clone, Default, Serialize)]
pub struct RootNode {
    pub model: Option<String>,
    /// Tokens EM CONTEXTO agora: entrada + cache lido + cache gravado da última mensagem. É o
    /// "tamanho" da conversa que o modelo carrega, e não a soma histórica.
    pub context_tokens: u64,
    pub started: Option<String>,
    pub ended: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct AgentsMap {
    pub root: RootNode,
    pub agents: Vec<AgentNode>,
}

/// Lê um `.jsonl` linha a linha (um sub-agente pode ter vários MB) e resume o que o mapa usa.
struct Resumo {
    primeiro: Option<String>,
    ultimo: Option<String>,
    /// `message.id` -> usage da ÚLTIMA linha com esse id.
    usage: HashMap<String, Value>,
    /// Ordem de chegada dos ids, para saber qual é a última mensagem.
    ordem: Vec<String>,
    modelo: Option<String>,
    ferramentas: u32,
}

fn resumir(p: &Path) -> Option<Resumo> {
    let f = std::fs::File::open(p).ok()?;
    let mut r = Resumo { primeiro: None, ultimo: None, usage: HashMap::new(), ordem: vec![], modelo: None, ferramentas: 0 };
    // Ferramenta contada por id: a mesma chamada também se repete nas linhas de streaming.
    let mut vistas = std::collections::HashSet::new();
    for linha in BufReader::new(f).lines().map_while(Result::ok) {
        let Ok(v) = serde_json::from_str::<Value>(&linha) else { continue };
        if let Some(ts) = v.get("timestamp").and_then(Value::as_str) {
            if r.primeiro.is_none() {
                r.primeiro = Some(ts.to_string());
            }
            r.ultimo = Some(ts.to_string());
        }
        if v.get("type").and_then(Value::as_str) != Some("assistant") {
            continue;
        }
        let Some(msg) = v.get("message") else { continue };
        if let Some(m) = msg.get("model").and_then(Value::as_str).filter(|m| *m != "<synthetic>") {
            r.modelo = Some(m.to_string());
        }
        for b in msg.get("content").and_then(Value::as_array).into_iter().flatten() {
            if b.get("type").and_then(Value::as_str) == Some("tool_use") {
                if let Some(id) = b.get("id").and_then(Value::as_str) {
                    if vistas.insert(id.to_string()) {
                        r.ferramentas += 1;
                    }
                }
            }
        }
        if let (Some(id), Some(u)) = (msg.get("id").and_then(Value::as_str), msg.get("usage")) {
            if !r.usage.contains_key(id) {
                r.ordem.push(id.to_string());
            }
            // A ÚLTIMA linha de cada id é a que vale: o streaming regrava com o total acumulado.
            r.usage.insert(id.to_string(), u.clone());
        }
    }
    Some(r)
}

/// Milissegundos entre dois ISO 8601 (`None` se não der para ler).
fn duracao(a: Option<&str>, b: Option<&str>) -> Option<u64> {
    let p = |s: &str| chrono::DateTime::parse_from_rfc3339(s).ok();
    let (a, b) = (p(a?)?, p(b?)?);
    u64::try_from((b - a).num_milliseconds()).ok()
}

/// Monta o mapa a partir do `.jsonl` da conversa. Sem pasta `subagents`: mapa só com a raiz.
pub fn map(session: &Path) -> anyhow::Result<AgentsMap> {
    let mut out = AgentsMap::default();

    // Raiz: modelo e tamanho do contexto vêm da ÚLTIMA mensagem do assistente.
    if let Some(r) = resumir(session) {
        out.root.started = r.primeiro.clone();
        out.root.ended = r.ultimo.clone();
        out.root.model = r.modelo.clone();
        if let Some(u) = r.ordem.last().and_then(|id| r.usage.get(id)) {
            let n = |k: &str| u.get(k).and_then(Value::as_u64).unwrap_or(0);
            out.root.context_tokens = n("input_tokens") + n("cache_read_input_tokens") + n("cache_creation_input_tokens");
        }
    }

    // `.../<proj>/<sessionId>.jsonl` -> `.../<proj>/<sessionId>/subagents`
    let dir = session.with_extension("").join("subagents");
    let Ok(rd) = std::fs::read_dir(&dir) else { return Ok(out) };
    for p in rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "jsonl")) {
        let stem = p.file_stem().unwrap_or_default().to_string_lossy().to_string();
        let agent_id = stem.strip_prefix("agent-").unwrap_or(&stem).to_string();
        let meta = tandem_core::accounts::read_json(&p.with_extension("meta.json")).unwrap_or(Value::Null);
        let txt = |k: &str| meta.get(k).and_then(Value::as_str).unwrap_or("").to_string();
        let Some(r) = resumir(&p) else { continue };
        let mut tokens = Tokens::default();
        for u in r.usage.values() {
            tokens.somar(u);
        }
        out.agents.push(AgentNode {
            agent_id,
            tool_use_id: txt("toolUseId"),
            parent_agent_id: meta.get("parentAgentId").and_then(Value::as_str).map(String::from),
            depth: meta.get("spawnDepth").and_then(Value::as_u64).unwrap_or(1) as u32,
            agent_type: txt("agentType"),
            description: txt("description"),
            model: r.modelo.clone(),
            duration_ms: duracao(r.primeiro.as_deref(), r.ultimo.as_deref()),
            started: r.primeiro,
            ended: r.ultimo,
            tokens,
            messages: r.usage.len() as u32,
            tool_calls: r.ferramentas,
            finished: meta.get("finished").and_then(Value::as_bool).unwrap_or(false),
            path: p.to_string_lossy().into_owned(),
        });
    }
    // Ordem estável: por início, e o que não tem início vai para o fim.
    out.agents.sort_by(|a, b| a.started.as_deref().unwrap_or("~").cmp(b.started.as_deref().unwrap_or("~")));
    Ok(out)
}

/// Comando: valida o caminho (só dentro das pastas de conversa das contas) e monta o mapa.
pub fn map_checked<R: tauri::Runtime>(app: &tauri::AppHandle<R>, path: &str) -> anyhow::Result<AgentsMap> {
    let cfg = state::config(app);
    let p = checked_session_path(&cfg, path)?;
    map(&p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Write;

    fn escreve(p: &Path, linhas: &[Value]) {
        let mut f = std::fs::File::create(p).unwrap();
        for l in linhas {
            writeln!(f, "{l}").unwrap();
        }
    }

    #[test]
    fn dedups_by_message_id_and_builds_the_tree() {
        let tmp = tempfile::tempdir().unwrap();
        let sessao = tmp.path().join("s1.jsonl");
        escreve(
            &sessao,
            &[
                json!({"type":"assistant","timestamp":"2026-11-09T12:00:00Z","message":{"id":"m1","model":"claude-opus-5","usage":{"input_tokens":5,"cache_read_input_tokens":1000,"cache_creation_input_tokens":200,"output_tokens":9}}}),
                json!({"type":"assistant","timestamp":"2026-11-09T12:01:00Z","message":{"id":"m2","model":"claude-opus-5","usage":{"input_tokens":7,"cache_read_input_tokens":3000,"cache_creation_input_tokens":0,"output_tokens":4}}}),
            ],
        );
        let sub = tmp.path().join("s1").join("subagents");
        std::fs::create_dir_all(&sub).unwrap();
        // Pai: a mensagem `a1` aparece DUAS vezes (streaming); só a segunda conta.
        escreve(
            &sub.join("agent-pai.jsonl"),
            &[
                json!({"type":"user","timestamp":"2026-11-09T12:00:01Z"}),
                json!({"type":"assistant","timestamp":"2026-11-09T12:00:02Z","message":{"id":"a1","model":"claude-haiku-5-5","usage":{"input_tokens":1,"output_tokens":10},"content":[{"type":"tool_use","id":"t1","name":"Agent"}]}}),
                json!({"type":"assistant","timestamp":"2026-11-09T12:00:03Z","message":{"id":"a1","model":"claude-haiku-5-5","usage":{"input_tokens":1,"output_tokens":50},"content":[{"type":"tool_use","id":"t1","name":"Agent"}]}}),
                json!({"type":"assistant","timestamp":"2026-11-09T12:00:41Z","message":{"id":"a2","model":"claude-haiku-5-5","usage":{"input_tokens":2,"output_tokens":20}}}),
            ],
        );
        std::fs::write(
            sub.join("agent-pai.meta.json"),
            r#"{"agentType":"Explore","description":"pai","toolUseId":"toolu_P","spawnDepth":1,"finished":true}"#,
        )
        .unwrap();
        escreve(
            &sub.join("agent-neto.jsonl"),
            &[
                json!({"type":"assistant","timestamp":"2026-11-09T12:00:10Z","message":{"id":"n1","model":"claude-haiku-5-5","usage":{"input_tokens":3,"output_tokens":7}}}),
            ],
        );
        std::fs::write(
            sub.join("agent-neto.meta.json"),
            r#"{"agentType":"Explore","description":"neto","toolUseId":"t1","parentAgentId":"pai","spawnDepth":2,"finished":true}"#,
        )
        .unwrap();

        let m = map(&sessao).unwrap();
        // Raiz: contexto = entrada + cache lido + cache gravado da ÚLTIMA mensagem (m2).
        assert_eq!(m.root.context_tokens, 7 + 3000);
        assert_eq!(m.root.model.as_deref(), Some("claude-opus-5"));

        let pai = m.agents.iter().find(|a| a.agent_id == "pai").unwrap();
        assert_eq!(pai.tokens.output, 50 + 20, "a primeira linha de a1 (10) não pode contar");
        assert_eq!(pai.messages, 2);
        assert_eq!(pai.tool_calls, 1, "a mesma chamada repetida no streaming conta uma vez");
        assert_eq!(pai.duration_ms, Some(40_000));
        assert_eq!(pai.depth, 1);
        assert!(pai.parent_agent_id.is_none());

        let neto = m.agents.iter().find(|a| a.agent_id == "neto").unwrap();
        assert_eq!(neto.parent_agent_id.as_deref(), Some("pai"));
        assert_eq!(neto.depth, 2);
        assert_eq!(neto.tool_use_id, "t1", "o neto liga na chamada feita DENTRO do pai");
    }

    #[test]
    fn conversation_without_subagents_has_just_the_root() {
        let tmp = tempfile::tempdir().unwrap();
        let sessao = tmp.path().join("s.jsonl");
        escreve(&sessao, &[json!({"type":"user","timestamp":"2026-11-09T12:00:00Z"})]);
        let m = map(&sessao).unwrap();
        assert!(m.agents.is_empty());
        assert_eq!(m.root.started.as_deref(), Some("2026-11-09T12:00:00Z"));
    }
}
