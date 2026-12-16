//! Testes de ponta a ponta da contagem de uso: indexar transcrições → atribuir → agregar.
//!
//! Os casos sintéticos cobrem o que as transcrições reais trazem: dono declarado
//! (`session-owner`), troca de organização no meio da conversa (`credential_org`), a mesma
//! conversa copiada em duas pastas de conta, conversa antiga sem dono nenhum, linhas de
//! streaming repetidas, blocos ancorados no reset real e a reconciliação plano × tokens.
//!
//! O último teste roda sobre uma **amostra das transcrições reais** da máquina (só leitura,
//! copiada para uma pasta temporária) e confere o somatório contra o `cost-state` que o
//! próprio CLI gravou. Se a máquina não tiver as pastas do Claude Code, ele é ignorado.

use tandem_core::config::{Account, Config};
use tandem_core::metrics::aggregate::{self, Filter, Granularity};
use tandem_core::metrics::attribution::{Identities, Via};
use tandem_core::metrics::limits::Anchor;
use tandem_core::metrics::pricing::Pricing;
use tandem_core::metrics::{diagnose, indexer, reconcile};
use tandem_core::store::Store;
use std::path::{Path, PathBuf};

const P_ACC: &str = "58488244-pessoal";
const P_ORG: &str = "org-pessoal";
const A_ACC: &str = "97f61462-trabalho";
const A_ORG: &str = "org-trabalho";

fn ids() -> Identities {
    use tandem_core::accounts::Identity;
    Identities {
        list: vec![
            (
                "pessoal".into(),
                Identity {
                    email: Some("eu@gmail.com".into()),
                    organization: Some("Pessoal".into()),
                    account_uuid: Some(P_ACC.into()),
                    organization_uuid: Some(P_ORG.into()),
                },
            ),
            (
                "trabalho".into(),
                Identity {
                    email: Some("eu@trabalho.com.br".into()),
                    organization: Some("Trabalho".into()),
                    account_uuid: Some(A_ACC.into()),
                    organization_uuid: Some(A_ORG.into()),
                },
            ),
        ],
    }
}

fn config(root: &Path) -> Config {
    let mut cfg = Config {
        default_account: "pessoal".into(),
        accounts: vec![Account {
            id: "pessoal".into(),
            name: "Pessoal".into(),
            config_dir: root.join("pessoal").to_string_lossy().into(),
            color: "#000".into(),
            default_model: None,
        }],
        ..Default::default()
    };
    cfg.accounts.push(Account {
        id: "trabalho".into(),
        name: "Trabalho".into(),
        config_dir: root.join("trabalho").to_string_lossy().into(),
        color: "#111".into(),
        default_model: None,
    });
    cfg.add_rule(r"C:\Trabalho", "trabalho").unwrap();
    cfg
}

/// Uma chamada à API na transcrição. `out` serve para diferenciar as linhas de streaming.
fn assistant(id: &str, req: &str, ts: &str, cwd: &str, out: u64, create: u64) -> String {
    format!(
        r#"{{"parentUuid":null,"message":{{"model":"claude-opus-5-5","id":"{id}","type":"message","content":[{{"type":"text","text":"x"}}],"usage":{{"input_tokens":5,"cache_creation_input_tokens":{create},"cache_read_input_tokens":2000,"output_tokens":{out},"output_tokens_details":{{"thinking_tokens":1}},"cache_creation":{{"ephemeral_5m_input_tokens":0,"ephemeral_1h_input_tokens":{create}}}}}}},"requestId":"{req}","type":"assistant","uuid":"u-{id}-{out}","timestamp":"{ts}","cwd":"{cwd}","sessionId":"s1"}}"#
    )
}

fn owner_line(acct: &str, org: &str) -> String {
    format!(r#"{{"type":"session-owner","accountUuid":"{acct}","organizationUuid":"{org}","sessionId":"s1"}}"#)
}

fn credential_line(org: &str, ts: &str) -> String {
    format!(r#"{{"type":"attachment","attachment":{{"type":"credential_org","organizationUuid":"{org}"}},"timestamp":"{ts}"}}"#)
}

fn write_session(acc: &Account, project_dir: &str, session: &str, lines: &[String]) -> PathBuf {
    let dir = acc.projects_dir().join(project_dir);
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(format!("{session}.jsonl"));
    std::fs::write(&p, lines.join("\n") + "\n").unwrap();
    p
}

fn index(store: &Store, cfg: &Config) -> indexer::IndexStats {
    indexer::index_accounts(store, &cfg.accounts, |_| {}).unwrap()
}

fn report(store: &Store, cfg: &Config) -> aggregate::Report {
    let f = Filter::default();
    let events = aggregate::load_events_with(store, cfg, &ids(), &f).unwrap();
    aggregate::report(&events, vec![], Granularity::Day, &Pricing::default(), 2_000_000_000, (None, None), &[], &ids())
}

/// O caso que motivou tudo: conversa rodada pela conta **pessoal** dentro de uma pasta da
/// **Trabalho**, com o histórico copiado para as duas pastas de conta.
#[test]
fn declared_owner_beats_folder_rule_and_copy_does_not_double_count() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(dir.path());
    let lines = vec![
        owner_line(P_ACC, P_ORG),
        assistant("m1", "r1", "2026-11-01T10:00:00Z", r"C:\\Trabalho\\Portal", 100, 1000),
        assistant("m2", "r2", "2026-11-01T10:05:00Z", r"C:\\Trabalho\\Portal", 200, 2000),
    ];
    // A mesma conversa existe nas duas pastas de conta (o histórico foi copiado).
    write_session(&cfg.accounts[0], "c--Trabalho-Portal", "s1", &lines);
    write_session(&cfg.accounts[1], "c--Trabalho-Portal", "s1", &lines);

    let store = Store::memory().unwrap();
    index(&store, &cfg);
    let rows: i64 = store.conn.query_row("SELECT count(*) FROM usage_events", [], |r| r.get(0)).unwrap();
    assert_eq!(rows, 2, "duas cópias da mesma conversa = dois eventos, não quatro");

    let r = report(&store, &cfg);
    assert_eq!(r.by_account.len(), 1);
    assert_eq!(r.by_account[0].0, "pessoal", "a pasta é da Trabalho, mas quem rodou foi a pessoal");
    assert_eq!(r.total.tokens.new_tokens(), 5 * 2 + 300 + 3000);
    assert_eq!(r.total.requests, 2);
    assert_eq!(r.attribution.declared_ratio, 1.0);
    assert_eq!(r.attribution.guessed_requests, 0);
    assert_eq!(r.by_identity.len(), 1, "uma identidade só");
    assert_eq!(r.by_identity[0].0.label, "eu@gmail.com (Pessoal)");
}

/// Troca de organização no meio da conversa: o que vem depois conta para a outra conta.
#[test]
fn org_boundary_splits_the_conversation() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(dir.path());
    let lines = vec![
        owner_line(P_ACC, P_ORG),
        assistant("m1", "r1", "2026-11-01T10:00:00Z", r"C:\\Projeto", 100, 0),
        credential_line(A_ORG, "2026-11-01T11:00:00Z"),
        assistant("m2", "r2", "2026-11-01T11:05:00Z", r"C:\\Projeto", 500, 0),
        // Volta para a organização pessoal.
        credential_line(P_ORG, "2026-11-01T12:00:00Z"),
        assistant("m3", "r3", "2026-11-01T12:05:00Z", r"C:\\Projeto", 50, 0),
    ];
    write_session(&cfg.accounts[0], "c--Projeto", "s1", &lines);

    let store = Store::memory().unwrap();
    index(&store, &cfg);
    let r = report(&store, &cfg);
    let by: std::collections::HashMap<_, _> = r.by_account.iter().map(|(a, s)| (a.as_str(), s.tokens.new_tokens())).collect();
    assert_eq!(by.get("trabalho").copied(), Some(505), "só o trecho com a credencial da Trabalho");
    assert_eq!(by.get("pessoal").copied(), Some(5 + 100 + 5 + 50));
    assert_eq!(r.attribution.declared_ratio, 1.0);
    let vias: Vec<&str> = r.attribution.by_via.iter().map(|(v, _)| v.as_str()).collect();
    assert!(vias.contains(&"owner") && vias.contains(&"org"), "{vias:?}");
}

/// Histórico antigo, sem `session-owner` nem `credential_org`: cai na regra de pasta e é
/// marcado como estimativa. Mudar a regra muda **só** esses eventos.
#[test]
fn rule_change_rewrites_only_the_guesses() {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = config(dir.path());
    // Conversa antiga (sem dono) numa pasta neutra.
    write_session(&cfg.accounts[0], "c--Neutro", "s1", &[assistant("m1", "r1", "2026-11-01T10:00:00Z", r"C:\\Neutro", 100, 0)]);
    // Conversa com dono declarado, na mesma pasta neutra.
    write_session(
        &cfg.accounts[0],
        "c--Neutro",
        "s2",
        &[owner_line(A_ACC, A_ORG), assistant("m2", "r2", "2026-11-01T11:00:00Z", r"C:\\Neutro", 100, 0)],
    );
    let store = Store::memory().unwrap();
    index(&store, &cfg);

    let antes = report(&store, &cfg);
    let conta_de = |r: &aggregate::Report, acc: &str| r.by_account.iter().find(|(a, _)| a == acc).map(|(_, s)| s.requests).unwrap_or(0);
    assert_eq!(conta_de(&antes, "pessoal"), 1, "o palpite cai na conta padrão");
    assert_eq!(conta_de(&antes, "trabalho"), 1, "o dono declarado é da Trabalho");

    // Regra nova: a pasta neutra agora é da Trabalho. **Sem reindexar.**
    cfg.add_rule(r"C:\Neutro", "trabalho").unwrap();
    let depois = report(&store, &cfg);
    assert_eq!(conta_de(&depois, "pessoal"), 0);
    assert_eq!(conta_de(&depois, "trabalho"), 2, "o palpite mudou de conta");
    assert_eq!(depois.attribution.guessed_requests, 1, "só um evento era palpite");
    assert_eq!(depois.attribution.declared_requests, 1);

    // E o evento com dono declarado continua com a identidade da transcrição, intacta.
    let (acct, org, via): (String, String, String) = store
        .conn
        .query_row("SELECT own_acct, own_org, via FROM usage_events WHERE key='m2:r2'", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap();
    assert_eq!((acct.as_str(), org.as_str(), Via::parse(&via)), (A_ACC, A_ORG, Via::Owner));
}

/// Streaming: a mesma mensagem aparece em várias linhas; vale a mais completa, uma vez só.
/// E a cópia em outra pasta não pode substituir a linha completa por uma parcial.
#[test]
fn streaming_lines_and_partial_copies_dedup() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(dir.path());
    write_session(
        &cfg.accounts[0],
        "c--Projeto",
        "s1",
        &[
            owner_line(P_ACC, P_ORG),
            assistant("m1", "r1", "2026-11-01T10:00:00Z", r"C:\\Projeto", 10, 0),
            assistant("m1", "r1", "2026-11-01T10:00:01Z", r"C:\\Projeto", 900, 0),
        ],
    );
    // Cópia truncada na outra conta (pegou só a primeira linha do streaming).
    write_session(
        &cfg.accounts[1],
        "c--Projeto",
        "s1",
        &[owner_line(P_ACC, P_ORG), assistant("m1", "r1", "2026-11-01T10:00:00Z", r"C:\\Projeto", 10, 0)],
    );

    let store = Store::memory().unwrap();
    index(&store, &cfg);
    let r = report(&store, &cfg);
    assert_eq!(r.total.requests, 1);
    assert_eq!(r.total.tokens.output, 900, "a linha completa vence, em qualquer ordem de leitura");
    assert_eq!(r.total.tokens.cache_read, 2000, "e a leitura de cache não soma duas vezes");
}

/// Transcrição reescrita (ficou menor): a conversa toda sai do índice e **todas** as cópias
/// voltam a ser lidas, senão sobrariam furos — a linha podia ter vindo da cópia da outra conta.
#[test]
fn rewritten_transcript_reindexes_every_copy() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(dir.path());
    let owner = owner_line(P_ACC, P_ORG);
    let m1 = assistant("m1", "r1", "2026-11-01T10:00:00Z", r"C:\\Projeto", 100, 0);
    // A cópia da conta pessoal tem a linha completa de `m2` (vence o conflito por ter mais
    // tokens); a da Trabalho só tem a linha parcial do streaming.
    let completa = assistant("m2", "r2", "2026-11-01T10:05:00Z", r"C:\\Projeto", 200, 0);
    let parcial = assistant("m2", "r2", "2026-11-01T10:05:00Z", r"C:\\Projeto", 20, 0);
    let a = write_session(&cfg.accounts[0], "c--Projeto", "s1", &[owner.clone(), m1.clone(), completa]);
    write_session(&cfg.accounts[1], "c--Projeto", "s1", &[owner.clone(), m1.clone(), parcial]);

    let store = Store::memory().unwrap();
    index(&store, &cfg);
    let r = report(&store, &cfg);
    assert_eq!((r.total.requests, r.total.tokens.output), (2, 300), "a linha completa (da conta pessoal) venceu");

    // A cópia da conta pessoal foi reescrita e ficou sem o `m2`.
    std::fs::write(&a, [owner, m1].join("\n") + "\n").unwrap();
    index(&store, &cfg);
    // Passada seguinte: a cópia da Trabalho é relida e devolve o `m2` que só existe lá.
    index(&store, &cfg);
    let r = report(&store, &cfg);
    assert_eq!((r.total.requests, r.total.tokens.output), (2, 120), "o evento voltou pela outra cópia, com o valor dela");
}

/// Blocos de 5h ancorados no `resets_at` real que a transcrição informou.
#[test]
fn blocks_anchored_from_transcript_limit_message() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(dir.path());
    // A mensagem de limite é escrita pelo CLI em horário local; monta uma coerente.
    use chrono::{Local, TimeZone};
    let hit = Local.with_ymd_and_hms(2026, 11, 9, 0, 57, 0).unwrap();
    let reset = Local.with_ymd_and_hms(2026, 11, 9, 1, 10, 0).unwrap();
    let ev_ts = (reset.timestamp() - 3600).max(0);
    let iso = |t: i64| chrono::DateTime::from_timestamp(t, 0).unwrap().to_rfc3339();
    let limit_line = format!(
        r#"{{"type":"assistant","timestamp":"{}","message":{{"model":"<synthetic>","id":"x","content":[{{"type":"text","text":"You've hit your 5-hour limit \u2014 resets 1:10am (America/Sao_Paulo)"}}],"usage":{{"input_tokens":0,"output_tokens":0}}}},"sessionId":"s1"}}"#,
        iso(hit.timestamp())
    );
    write_session(
        &cfg.accounts[0],
        "c--Projeto",
        "s1",
        &[owner_line(P_ACC, P_ORG), assistant("m1", "r1", &iso(ev_ts), r"C:\\Projeto", 100, 0), limit_line],
    );

    let store = Store::memory().unwrap();
    let st = index(&store, &cfg);
    assert_eq!(st.limit_hits, 1, "a mensagem de limite virou âncora");

    let ids = ids();
    let resolve = |acct: &str, org: &str, folder: &str| -> String { ids.account_of(acct, org).map(String::from).unwrap_or_else(|| folder.into()) };
    let anchors: Vec<Anchor> = tandem_core::metrics::limits::window_anchors(&store, "five_hour", &resolve).unwrap();
    assert_eq!(anchors.len(), 1);
    assert_eq!(anchors[0].account, "pessoal");
    assert_eq!(anchors[0].resets_at, reset.timestamp());

    let events = aggregate::load_events_with(&store, &cfg, &ids, &Filter::default()).unwrap();
    let blocks = aggregate::blocks(&events, &Pricing::default(), reset.timestamp() + 60, &anchors);
    assert_eq!(blocks.len(), 1);
    assert!(blocks[0].anchored, "bloco real, não heurístico");
    assert_eq!(blocks[0].source, "hit");
    assert_eq!((blocks[0].start, blocks[0].end), (reset.timestamp() - 5 * 3600, reset.timestamp()));

    // Sem âncora nenhuma, o mesmo evento cai na heurística da hora cheia.
    let blocks = aggregate::blocks(&events, &Pricing::default(), reset.timestamp() + 60, &[]);
    assert!(!blocks[0].anchored && blocks[0].source == "estimado");
    assert_eq!(blocks[0].start % 3600, 0);
}

/// Reconciliação: duas janelas de 5h que bateram 100% dão a taxa %/Mtok e o % do projeto.
#[test]
fn reconciliation_from_transcript_windows() {
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(dir.path());
    let store = Store::memory().unwrap();
    let span = 5 * 3600;
    let base = 1_793_000_000 - 1_793_000_000 % span;
    // 6 janelas, 2 Mtok de tokens novos cada -> 50%/Mtok.
    for i in 0..6i64 {
        let reset = base + (i + 1) * span;
        store
            .conn
            .execute(
                "INSERT INTO limit_hits(kind,resets_at,own_acct,own_org,account,ts) VALUES ('five_hour',?1,?2,?3,'pessoal',?4)",
                rusqlite::params![reset, P_ACC, P_ORG, reset - 60],
            )
            .unwrap();
        let iso = |t: i64| chrono::DateTime::from_timestamp(t, 0).unwrap().to_rfc3339();
        write_session(
            &cfg.accounts[0],
            "c--Projeto",
            &format!("s{i}"),
            &[owner_line(P_ACC, P_ORG), assistant(&format!("a{i}"), &format!("r{i}"), &iso(reset - span + 600), r"C:\\Projeto", 999_995, 1_000_000)],
        );
    }
    index(&store, &cfg);
    let r = reconcile::reconcile(&store, &cfg, "pessoal", "five_hour").unwrap();
    assert_eq!(r.samples.len(), 6, "{}", r.note);
    assert_eq!(r.confidence, reconcile::Confidence::High, "{}", r.note);
    let rate = r.overall_percent_per_mtok.unwrap();
    assert!((rate - 50.0).abs() < 1.0, "taxa {rate}");

    let events = aggregate::load_events_with(&store, &cfg, &ids(), &Filter { project: Some(r"C:\Projeto".into()), ..Default::default() }).unwrap();
    let (pct, margin) = r.share_of(&events).unwrap();
    // 6 janelas cheias ≈ 600% de uma janela de 5h.
    assert!((pct - 600.0).abs() < 20.0, "pct {pct}");
    assert!(margin > 0.0);
}

// ---------------------------------------------------------------------------
// Amostra das transcrições reais desta máquina (só leitura)

fn real_roots() -> Vec<PathBuf> {
    let home = tandem_core::paths::home();
    [home.join(".claude"), home.join(".claude-trabalho")].into_iter().filter(|d| d.join("projects").is_dir()).collect()
}

/// Copia conversas reais (pequenas e com `cost-state`) para uma pasta temporária e confere o
/// somatório dos eventos contra o `cost-state` gravado pelo CLI.
///
/// A conferência é feita na **leitura de cache**: é o campo em que as duas contagens batem
/// (ver `metrics::diagnose`). Tokens novos divergem por construção, porque o `cost-state` é
/// um acumulador do CLI e a soma do Tandem é chamada por chamada.
#[test]
fn real_transcripts_match_cost_state_on_cache_read() {
    let roots = real_roots();
    if roots.is_empty() {
        eprintln!("ignorado: esta máquina não tem ~/.claude com projects/");
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let cfg = config(dir.path());
    let dest = cfg.accounts[0].projects_dir().join("c--real");
    std::fs::create_dir_all(&dest).unwrap();

    let mut copied = 0usize;
    for root in roots {
        let acc = Account { id: "x".into(), name: "x".into(), config_dir: root.to_string_lossy().into(), color: "#0".into(), default_model: None };
        let mut files = indexer::all_jsonl(&acc);
        files.sort();
        for f in files {
            if copied >= 8 {
                break;
            }
            // Só arquivos de conversa (não subagentes), pequenos e com `cost-state`.
            if f.parent().and_then(Path::file_name).is_some_and(|n| n == "subagents") {
                continue;
            }
            let Ok(md) = std::fs::metadata(&f) else { continue };
            if md.len() > 6 << 20 || md.len() < 50 << 10 {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&f) else { continue };
            if !text.contains("\"cost-state\"") {
                continue;
            }
            let name = f.file_name().unwrap().to_string_lossy().to_string();
            if dest.join(&name).exists() {
                continue;
            }
            std::fs::write(dest.join(&name), &text).unwrap();
            copied += 1;
        }
    }
    if copied == 0 {
        eprintln!("ignorado: nenhuma conversa real pequena com cost-state encontrada");
        return;
    }

    let store = Store::memory().unwrap();
    let st = index(&store, &cfg);
    assert!(st.events > 0, "a amostra tem eventos");
    assert!(st.costs > 0, "a amostra tem cost-state");

    let d = diagnose::run(&store, &cfg, 0.01, 5).unwrap();
    assert!(d.checked > 0, "alguma conversa pôde ser conferida");
    if d.complete == 0 {
        eprintln!("amostra só com cost-state parcial ({} conversas); nada a comparar", d.partial);
        return;
    }
    assert!(
        d.cache_read_diff_ratio.abs() < 0.05,
        "a leitura de cache tinha de bater com o cost-state: {:+.2}% em {} conversa(s) ({} eventos)",
        d.cache_read_diff_ratio * 100.0,
        d.complete,
        st.events
    );
    eprintln!(
        "amostra real: {} conversa(s) completas de {} copiadas, {} eventos, leitura de cache {:+.3}%, tokens novos {:+.3}%",
        d.complete,
        copied,
        st.events,
        d.cache_read_diff_ratio * 100.0,
        d.total_diff_ratio * 100.0
    );
}
