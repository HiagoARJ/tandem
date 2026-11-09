//! `relay`: CLI do Relay. Gerencia contas, copia histórico e mostra consumo.
//! O app gráfico (Tauri) usa o mesmo `relay-core`.
//!
//! Sobre os números de consumo: o principal é **tokens novos** (entrada + saída + escrita de
//! cache), que é o que pesa no plano. Leitura de cache e total processado aparecem ao lado,
//! menores, porque inflam o número sem significar gasto. Cada bloco e cada custo diz de onde
//! veio (`oficial`, `estimado`, `real`, `ancorado`).

use anyhow::{bail, Context, Result};
use chrono::{Local, TimeZone, Utc};
use clap::{Parser, Subcommand, ValueEnum};
use relay_core::accounts;
use relay_core::config::Config;
use relay_core::metrics::aggregate::{self, Filter, Granularity};
use relay_core::metrics::attribution::Identities;
use relay_core::metrics::{diagnose, indexer, limits, reconcile};
use relay_core::migrate;
use relay_core::sessions;
use relay_core::store::Store;
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "relay", version, about = "Várias contas do Claude Code ao mesmo tempo, uma por projeto")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Lista as contas, quem está logado e os limites atuais.
    Accounts,
    /// Gerencia contas.
    Account {
        #[command(subcommand)]
        cmd: AccountCmd,
    },
    /// Adiciona uma regra: pastas sob <prefix> usam <account>.
    Rule { prefix: String, account: String },
    /// Mostra qual conta é dona de uma pasta.
    Where { path: Option<PathBuf> },
    /// Copia o histórico dos projetos sob --match de uma conta para outra (nunca sobrescreve).
    Migrate {
        #[arg(long)]
        to: String,
        #[arg(long = "match")]
        prefix: String,
        /// Conta de origem (padrão: a conta padrão).
        #[arg(long)]
        from: Option<String>,
        /// Copiar também settings, commands, skills, agents, CLAUDE.md.
        #[arg(long)]
        shared: bool,
        /// Reinstalar no destino os plugins habilitados.
        #[arg(long)]
        plugins: bool,
        /// Perfil {creds, account} do antigo switch.cjs para logar sem navegador.
        #[arg(long)]
        creds_profile: Option<PathBuf>,
        /// Arquivo de commands/ a não copiar (repetível). Padrão: <id-de-cada-conta>.md
        #[arg(long = "exclude-command")]
        exclude_command: Vec<String>,
        /// Executa de verdade (sem isso é só simulação).
        #[arg(long)]
        apply: bool,
        /// Lista cada ação (sem isso, resume por tipo).
        #[arg(long)]
        verbose: bool,
    },
    /// Lista conversas por projeto.
    Sessions {
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        project: Option<String>,
        #[arg(long, default_value_t = 10)]
        limit: usize,
    },
    /// Atualiza o índice de consumo (incremental).
    Index {
        /// Apaga o índice e lê tudo de novo.
        #[arg(long)]
        full: bool,
    },
    /// Relatório de consumo de tokens.
    Usage {
        /// Conta(s). Padrão: todas.
        #[arg(long)]
        account: Vec<String>,
        #[arg(long)]
        project: Option<String>,
        #[arg(long)]
        model: Option<String>,
        /// Período: 24h, 7d, 30d, all ou data AAAA-MM-DD.
        #[arg(long, default_value = "7d")]
        since: String,
        #[arg(long, value_enum, default_value_t = By::Day)]
        by: By,
        /// Lista conversa por conversa, com o dono declarado e o custo oficial (conferência).
        #[arg(long)]
        by_session: bool,
        /// Quantas conversas listar com --by-session.
        #[arg(long, default_value_t = 20)]
        limit: usize,
        /// Ignora o que é só palpite pela pasta (conta apenas dono declarado).
        #[arg(long)]
        declared_only: bool,
        /// Não indexa antes (usa o que já está no banco).
        #[arg(long)]
        no_index: bool,
        #[arg(long)]
        json: bool,
    },
    /// Limites do plano (5h, semanal, créditos) com projeção e origem do dado.
    Limits {
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Confere o somatório dos eventos contra o `cost-state` de cada conversa.
    Diagnose {
        /// Diferença relativa aceita (0.01 = 1%).
        #[arg(long, default_value_t = 0.01)]
        tolerance: f64,
        /// Quantas conversas divergentes listar.
        #[arg(long, default_value_t = 10)]
        worst: usize,
        #[arg(long)]
        json: bool,
    },
    /// Reconciliação plano × tokens: quanto de plano cada milhão de tokens consome.
    Plan {
        #[arg(long)]
        account: Option<String>,
        /// Janela: five_hour ou seven_day.
        #[arg(long, default_value = "five_hour")]
        kind: String,
        /// Estima quanto este projeto consumiu da janela.
        #[arg(long)]
        project: Option<String>,
        /// Período dos eventos do projeto (padrão 7d).
        #[arg(long, default_value = "7d")]
        since: String,
        #[arg(long)]
        json: bool,
    },
}

#[derive(Subcommand)]
enum AccountCmd {
    /// Cria conta nova (pasta ~/.claude-<id>).
    Add {
        id: String,
        #[arg(long)]
        name: Option<String>,
        #[arg(long)]
        dir: Option<String>,
        #[arg(long)]
        color: Option<String>,
        /// Pastas desta conta (repetível).
        #[arg(long)]
        prefix: Vec<String>,
        /// Importa credenciais de um perfil do switch.cjs.
        #[arg(long)]
        import_profile: Option<PathBuf>,
    },
    /// Remove do app (a pasta da conta não é apagada).
    Remove { id: String },
    /// Login no navegador para a conta.
    Login { id: String },
    /// Status oficial (`claude auth status`) da conta.
    Status { id: String },
}

#[derive(Clone, Copy, ValueEnum)]
enum By {
    Hour,
    Day,
    Week,
    Month,
}

fn main() {
    if let Err(e) = run(Cli::parse()) {
        eprintln!("erro: {e:#}");
        std::process::exit(1);
    }
}

fn human(n: u64) -> String {
    match n {
        n if n >= 1_000_000_000 => format!("{:.2}B", n as f64 / 1e9),
        n if n >= 1_000_000 => format!("{:.2}M", n as f64 / 1e6),
        n if n >= 1_000 => format!("{:.1}k", n as f64 / 1e3),
        n => n.to_string(),
    }
}

fn humanf(n: f64) -> String {
    human(n.round().max(0.0) as u64)
}

fn when(ts: i64) -> String {
    Local.timestamp_opt(ts, 0).single().map_or("?".into(), |d| d.format("%d/%m %H:%M").to_string())
}

fn bar(pct: f64) -> String {
    let n = ((pct / 100.0) * 20.0).round().clamp(0.0, 20.0) as usize;
    format!("[{}{}]", "#".repeat(n), ".".repeat(20 - n))
}

fn parse_since(s: &str) -> Result<Option<i64>> {
    let now = Utc::now().timestamp();
    if s == "all" {
        return Ok(None);
    }
    if let Some(h) = s.strip_suffix('h') {
        return Ok(Some(now - h.parse::<i64>()? * 3600));
    }
    if let Some(d) = s.strip_suffix('d') {
        return Ok(Some(now - d.parse::<i64>()? * 86400));
    }
    let d = chrono::NaiveDate::parse_from_str(s, "%Y-%m-%d").context("use 24h, 7d, all ou AAAA-MM-DD")?;
    Ok(Some(Local.from_local_datetime(&d.and_hms_opt(0, 0, 0).unwrap()).earliest().unwrap().timestamp()))
}

/// Indexa todas as contas mostrando progresso no stderr (a saída do relatório fica limpa).
fn index_all(cfg: &Config, store: &Store) -> Result<()> {
    let mut last = std::time::Instant::now();
    let st = indexer::index_accounts(store, &cfg.accounts, |p| {
        if p.files_done == p.files_total || last.elapsed().as_millis() > 400 {
            last = std::time::Instant::now();
            eprint!("\ríndice {}: {}/{} arquivos, {:.0} MB   ", p.account, p.files_done, p.files_total, p.bytes_read as f64 / 1_048_576.0);
        }
    })?;
    if st.files_read > 0 {
        eprintln!(
            "\ríndice: {} de {} arquivo(s) lido(s), {:.1} MB, {} evento(s), {} cost-state, {} âncora(s) de limite em {:.1}s",
            st.files_read,
            st.files_seen,
            st.bytes_read as f64 / 1_048_576.0,
            st.events,
            st.costs,
            st.limit_hits,
            st.millis as f64 / 1000.0
        );
    } else {
        eprint!("\r");
    }
    for a in &cfg.accounts {
        if let Some(l) = limits::read(a) {
            limits::snapshot(store, &l)?;
        }
    }
    Ok(())
}

fn run(cli: Cli) -> Result<()> {
    let mut cfg = Config::load_or_default()?;
    match cli.cmd {
        Cmd::Accounts => {
            println!("config: {}\n", relay_core::config::config_path().display());
            let store = Store::open_default().ok();
            for a in &cfg.accounts {
                let s = accounts::status(a);
                let def = if a.id == cfg.default_account { " (padrão)" } else { "" };
                println!("● {}{}  [{}]", a.id, def, a.name);
                println!("    pasta: {}{}", s.dir.display(), if s.dir_exists { "" } else { "  (não existe ainda)" });
                println!("    login: {}", s.identity.as_ref().map_or("não logado".into(), |i| i.label()));
                // Usa a visão efetiva (cache + ao vivo), igual ao app.
                if let Some(st) = &store {
                    if let Ok(Some((l, meta))) = limits::effective(st, a, None) {
                        for (w, (_, src)) in l.windows.iter().zip(meta) {
                            println!("    {:<28} {:>5.1}% {}  ({})", w.label, w.percent, bar(w.percent), src.label());
                        }
                    }
                }
                let rules: Vec<_> = cfg.rules.iter().filter(|r| r.account == a.id).map(|r| r.prefix.as_str()).collect();
                if !rules.is_empty() {
                    println!("    pastas: {}", rules.join(" | "));
                }
                println!();
            }
        }
        Cmd::Account { cmd } => match cmd {
            AccountCmd::Add { id, name, dir, color, prefix, import_profile } => {
                cfg.add_account(&id, name.as_deref(), dir.as_deref(), color.as_deref())?;
                for p in &prefix {
                    cfg.add_rule(p, &id)?;
                }
                let acc = cfg.account(&id).unwrap().clone();
                std::fs::create_dir_all(acc.dir())?;
                cfg.save()?;
                println!("conta '{id}' criada: {}", acc.dir().display());
                if let Some(p) = import_profile {
                    for l in accounts::import_switch_profile(&acc, &p)? {
                        println!("  {l}");
                    }
                }
                println!("próximos passos: `relay migrate --to {id} --match <pasta> --shared --plugins` e, se precisar, `relay account login {id}`");
            }
            AccountCmd::Remove { id } => {
                let dir = cfg.account(&id).map(|a| a.dir());
                cfg.remove_account(&id)?;
                cfg.save()?;
                println!("conta '{id}' removida do app. Pasta mantida: {}", dir.unwrap().display());
            }
            AccountCmd::Login { id } => {
                let a = cfg.account(&id).context("conta não existe")?.clone();
                accounts::login(&cfg, &a)?;
                println!("{}", serde_json::to_string_pretty(&accounts::auth_status(&cfg, &a)?)?);
            }
            AccountCmd::Status { id } => {
                let a = cfg.account(&id).context("conta não existe")?;
                println!("{}", serde_json::to_string_pretty(&accounts::auth_status(&cfg, a)?)?);
            }
        },
        Cmd::Rule { prefix, account } => {
            cfg.add_rule(&prefix, &account)?;
            cfg.save()?;
            println!("{prefix} -> {account}");
            println!("(só muda conversas sem dono declarado: o que a transcrição declara não é reescrito)");
        }
        Cmd::Where { path } => {
            let p = path.map_or_else(std::env::current_dir, Ok)?;
            let a = cfg.account_for(&p.to_string_lossy());
            println!("{} -> {} ({})", p.display(), a.id, a.dir().display());
        }
        Cmd::Migrate { to, prefix, from, shared, plugins, creds_profile, exclude_command, apply, verbose } => {
            let from = cfg.account(from.as_deref().unwrap_or(&cfg.default_account)).context("conta de origem não existe")?.clone();
            let to_acc = cfg.account(&to).with_context(|| format!("conta '{to}' não existe; crie com `relay account add {to}`"))?.clone();
            let exclude = if exclude_command.is_empty() { cfg.accounts.iter().map(|a| format!("{}.md", a.id)).collect() } else { exclude_command };
            let opt = migrate::Options { copy_shared: shared, creds_profile, exclude_commands: exclude, install_plugins: plugins };
            let plan = migrate::plan(&from, &to_acc, &prefix, &opt)?;
            println!("{} -> {}  (pastas sob {})", plan.from, plan.to, plan.prefix);
            println!("{} conversa(s) encontradas", plan.sessions.len());
            if plan.actions.is_empty() {
                println!("nada a copiar: destino já está em dia.");
                return Ok(());
            }
            let mut grouped: std::collections::BTreeMap<String, (usize, usize, u64)> = Default::default();
            for a in &plan.actions {
                match a {
                    migrate::Action::CopyTree { what, files, bytes, .. } if !verbose && (what == "file-history" || what == "projeto") => {
                        let g = grouped.entry(what.clone()).or_default();
                        g.0 += 1;
                        g.1 += files;
                        g.2 += bytes;
                    }
                    _ => println!("  - {}", a.describe()),
                }
            }
            for (what, (n, files, bytes)) in grouped {
                println!("  - {what}: {n} pasta(s), {files} arquivo(s), {:.1} MB", bytes as f64 / 1_048_576.0);
            }
            if !apply {
                println!("\nsimulação. Rode de novo com --apply para copiar.");
                return Ok(());
            }
            for l in migrate::apply(&cfg, &to_acc, &plan, &opt)? {
                println!("  ✓ {l}");
            }
            if !cfg.rules.iter().any(|r| relay_core::paths::norm(&r.prefix) == relay_core::paths::norm(&prefix)) {
                cfg.add_rule(&prefix, &to)?;
                cfg.save()?;
                println!("regra adicionada: {prefix} -> {to}");
            }
        }
        Cmd::Sessions { account, project, limit } => {
            let store = Store::open_default()?;
            for a in cfg.accounts.iter().filter(|a| account.as_deref().map_or(true, |x| x == a.id)) {
                let mut metas = vec![];
                for f in sessions::session_files(a) {
                    let md = std::fs::metadata(&f)?;
                    let (key, size, mtime) = (f.to_string_lossy().to_string(), md.len() as i64, sessions::mtime_secs(&md));
                    let m = match store.cached_meta(&key, size, mtime)?.and_then(|j| serde_json::from_str(&j).ok()) {
                        Some(m) => m,
                        None => {
                            let m = sessions::read_meta(&a.id, &f)?;
                            store.put_meta(&key, size, mtime, &serde_json::to_string(&m)?)?;
                            m
                        }
                    };
                    let owner_ok = m.cwd.as_deref().map_or(true, |c| cfg.account_for(c).id == a.id);
                    let proj_ok = project.as_deref().map_or(true, |p| m.cwd.as_deref().is_some_and(|c| relay_core::paths::has_prefix(c, p)));
                    if owner_ok && proj_ok && (m.prompts > 0 || m.assistant_messages > 0) {
                        metas.push(m);
                    }
                }
                let groups = sessions::group_by_project(metas);
                println!("● {} ({} projeto(s))", a.id, groups.len());
                for (proj, list) in groups {
                    println!("  {proj}  [{} conversa(s)]", list.len());
                    for s in list.iter().take(limit) {
                        println!(
                            "    {}  {}  {:>3} prompts  {}",
                            s.updated.as_deref().map_or("?", |u| &u[..16.min(u.len())]),
                            &s.id[..8.min(s.id.len())],
                            s.prompts,
                            s.display_title()
                        );
                    }
                }
                println!();
            }
        }
        Cmd::Index { full } => {
            let store = Store::open_default()?;
            if full {
                store.reset_index()?;
                println!("índice apagado (versão {}): lendo tudo de novo.", relay_core::store::INDEX_VERSION);
            }
            index_all(&cfg, &store)?;
            let (guessed, total) = indexer::guessed_share(&store)?;
            println!("índice atualizado: {total} evento(s), {guessed} sem dono declarado ({:.1}% estimado).", pct(guessed, total));
        }
        Cmd::Usage { account, project, model, since, by, by_session, limit, declared_only, no_index, json } => {
            let store = Store::open_default()?;
            if !no_index {
                index_all(&cfg, &store)?;
            }
            for a in &account {
                if cfg.account(a).is_none() {
                    bail!("conta '{a}' não existe");
                }
            }
            let f = Filter {
                accounts: (!account.is_empty()).then_some(account),
                project,
                model,
                from: parse_since(&since)?,
                declared_only,
                ..Default::default()
            };
            let g = match by {
                By::Hour => Granularity::Hour,
                By::Day => Granularity::Day,
                By::Week => Granularity::Week,
                By::Month => Granularity::Month,
            };
            let r = aggregate::build(&store, &cfg, &f, g)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&r)?);
                return Ok(());
            }
            print_report(&r, &since);
            if by_session {
                print_sessions(&store, &r, &f, limit)?;
            }
        }
        Cmd::Limits { account, json } => {
            let store = Store::open_default()?;
            let now = Utc::now();
            let mut all = vec![];
            for a in cfg.accounts.iter().filter(|a| account.as_deref().map_or(true, |x| x == a.id)) {
                let Some((l, meta)) = limits::effective(&store, a, None)? else {
                    println!("● {}: sem dado de limite (nem cache do CLI nem medição ao vivo)", a.id);
                    println!("    abra uma conversa nesta conta no app para o Relay captar um `rate_limit_event`\n");
                    continue;
                };
                limits::snapshot(&store, &l)?;
                let mut rows = vec![];
                for (w, (ms, src)) in l.windows.iter().zip(&meta) {
                    let measured = chrono::DateTime::from_timestamp_millis(*ms).unwrap_or(now);
                    rows.push((w.clone(), limits::project(&store, &a.id, w, now, measured)?, *ms, *src));
                }
                if json {
                    all.push(serde_json::json!({
                        "limits": l,
                        "windows": rows.iter().map(|(w, p, ms, src)| serde_json::json!({
                            "window": w, "projection": p, "measured_ms": ms, "source": src
                        })).collect::<Vec<_>>()
                    }));
                    continue;
                }
                let newest = meta.iter().map(|(ms, _)| *ms).max().unwrap_or(0);
                let age = (now.timestamp_millis() - newest).max(0) / 60_000;
                println!("● {}  (medido há {} min){}", a.id, age, if l.other_identity { "  ⚠ cache de outra conta" } else { "" });
                for (w, p, _, src) in &rows {
                    let reset = w.resets_at.as_deref().and_then(indexer::parse_ts).map(when).unwrap_or_default();
                    println!(
                        "  {:<28} {:>5.1}% {}  reset {}  [{}] {}",
                        w.label,
                        w.percent,
                        bar(w.percent),
                        reset,
                        src.label(),
                        w.severity.as_deref().unwrap_or("")
                    );
                    if p.expired {
                        println!("  {:<28} janela já reiniciou desde a leitura; abra uma conversa para atualizar", "");
                        continue;
                    }
                    let rate = p.recent_rate.or(p.avg_rate);
                    if let Some(rate) = rate {
                        if p.hits_100_at.is_some_and(|t| t < now) {
                            println!("  {:<28} ritmo {:.1}%/h na leitura; dado desatualizado, abra uma conversa para atualizar", "", rate);
                            continue;
                        }
                        let eta = p.hits_100_at.map(|t| when(t.timestamp())).unwrap_or_else(|| "-".into());
                        println!(
                            "  {:<28} ritmo {:.1}%/h ({}), 100% em {} {}",
                            "",
                            rate,
                            if p.recent_rate.is_some() { "recente" } else { "média da janela" },
                            eta,
                            if p.hits_before_reset { "⚠ ANTES do reset" } else { "(depois do reset)" }
                        );
                    }
                }
                if let Some(e) = &l.extra {
                    println!(
                        "  Créditos extras: {:.2}/{:.2} {} ({:.0}%) {}",
                        e.used,
                        e.limit,
                        e.currency,
                        e.percent,
                        if e.enabled { "ativado".into() } else { format!("desativado ({})", e.disabled_reason.as_deref().unwrap_or("-")) }
                    );
                }
                if !l.breakdown.is_empty() {
                    let b: Vec<_> = l.breakdown.iter().map(|(n, p)| format!("{n} {p:.0}%")).collect();
                    println!("  Semana por superfície: {}", b.join(" · "));
                }
                println!();
            }
            if json {
                println!("{}", serde_json::to_string_pretty(&all)?);
            }
        }
        Cmd::Diagnose { tolerance, worst, json } => {
            let store = Store::open_default()?;
            index_all(&cfg, &store)?;
            let d = diagnose::run(&store, &cfg, tolerance, worst)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&d)?);
                return Ok(());
            }
            println!("Conferência contra o `cost-state` do próprio CLI");
            println!("  {} conversa(s) com cost-state, {} sem nada para comparar", d.checked, d.without_official);
            println!("  cost-state completo: {}  |  ainda sendo gravado (não comparável): {}", d.complete, d.partial);
            println!("  dentro da tolerância de {:.1}%: {}  |  divergentes: {}", tolerance * 100.0, d.ok, d.diverging);
            println!(
                "  leitura de cache: oficial {}  indexado {}  diferença {:+.3}%   <- é este que precisa bater",
                human(d.official_cache_read),
                human(d.indexed_cache_read),
                d.cache_read_diff_ratio * 100.0
            );
            println!(
                "  tokens novos:     oficial {}  indexado {}  diferença {:+.3}%",
                human(d.official_new_tokens),
                human(d.indexed_new_tokens),
                d.total_diff_ratio * 100.0
            );
            println!("  custo das conversas completas: oficial US$ {:.2}  estimado pela tabela US$ {:.2}", d.official_usd, d.estimated_usd);
            println!("\n  {}", d.note);
            if !d.worst.is_empty() {
                println!("\nMaiores divergências (só conversas com cost-state completo)");
                for c in &d.worst {
                    println!(
                        "  {}  {:<8} {:>9} oficial  {:>9} indexado  {:+.2}%  {}  [{}]",
                        &c.session[..8.min(c.session.len())],
                        c.account,
                        human(c.official.new_tokens()),
                        human(c.indexed.new_tokens()),
                        c.diff_ratio * 100.0,
                        if c.ok { "ok" } else { "DIVERGE" },
                        c.via
                    );
                    for m in c.models.iter().filter(|m| m.diff_new_tokens != 0) {
                        println!("        {:<22} {:+}", m.model, m.diff_new_tokens);
                    }
                }
            }
        }
        Cmd::Plan { account, kind, project, since, json } => {
            let store = Store::open_default()?;
            let ids = Identities::load(&cfg);
            let accounts: Vec<String> = match account {
                Some(a) => {
                    if cfg.account(&a).is_none() {
                        bail!("conta '{a}' não existe");
                    }
                    vec![a]
                }
                None => cfg.accounts.iter().map(|a| a.id.clone()).collect(),
            };
            let mut out = vec![];
            for id in accounts {
                let rec = reconcile::reconcile(&store, &cfg, &id, &kind)?;
                let share = match &project {
                    Some(p) => {
                        let f = Filter {
                            accounts: Some(vec![id.clone()]),
                            project: Some(p.clone()),
                            from: parse_since(&since)?,
                            ..Default::default()
                        };
                        let evs = aggregate::load_events_with(&store, &cfg, &ids, &f)?;
                        let tok: u64 = evs.iter().map(|e| e.tokens.new_tokens()).sum();
                        rec.share_of(&evs).map(|(pct, margin)| (pct, margin, tok, evs.len()))
                    }
                    None => None,
                };
                if json {
                    out.push(serde_json::json!({"reconciliation": rec, "project_share": share.map(|(p, m, t, n)|
                        serde_json::json!({"percent": p, "margin": m, "new_tokens": t, "events": n}))}));
                    continue;
                }
                println!("● {}  janela {} ({:.0}h)", id, rec.kind, rec.window_hours);
                println!("  confiança: {} — {}", rec.confidence.label(), rec.note);
                if let Some(o) = rec.overall_percent_per_mtok {
                    let faixa = match (rec.overall_low, rec.overall_high) {
                        (Some(l), Some(h)) => format!("  (observado de {l:.0} a {h:.0})"),
                        _ => String::new(),
                    };
                    println!("  taxa única: {o:.1}% da janela por milhão de tokens novos{faixa}");
                }
                for r in &rec.rates {
                    println!("  {:<24} {:>7.2}%/Mtok   ({} intervalo(s), {:.2} Mtok observados)", r.model, r.percent_per_mtok, r.samples, r.mtok);
                }
                if !rec.samples.is_empty() {
                    println!(
                        "  ajuste {:.0}% (r² {:.2}), erro médio {:.1} ponto(s) percentual(is), {} intervalo(s):",
                        rec.fit_quality * 100.0,
                        rec.r2,
                        rec.mean_abs_error,
                        rec.samples.len()
                    );
                    for s in rec.samples.iter().take(8) {
                        println!(
                            "    {} → {}  {:>5.1}% observado  {:>5.1}% previsto  {:>9} tokens novos  [{}]",
                            when(s.from),
                            when(s.to),
                            s.percent,
                            s.predicted,
                            human(s.new_tokens),
                            s.from_source
                        );
                    }
                }
                match (&project, share) {
                    (Some(p), Some((pct, margin, tok, n))) => {
                        println!("\n  {p} ({since}): {} tokens novos em {n} chamada(s)", human(tok));
                        // Acima de 100% o "%" da janela deixa de ajudar: vira "quantas janelas".
                        if pct > 100.0 {
                            println!(
                                "  ≈ {:.1} janela(s) de {:.0}h (entre {:.1} e {:.1}) — estimativa, confiança {}",
                                pct / 100.0,
                                rec.window_hours,
                                (pct - margin).max(0.0) / 100.0,
                                (pct + margin) / 100.0,
                                rec.confidence.label()
                            );
                        } else {
                            println!(
                                "  ≈ {:.1}% ± {:.1} da janela de {:.0}h — estimativa, confiança {}",
                                pct,
                                margin,
                                rec.window_hours,
                                rec.confidence.label()
                            );
                        }
                    }
                    (Some(p), None) => println!("\n  {p}: não dá para estimar o % da janela com os dados de hoje."),
                    _ => {}
                }
                println!();
            }
            if json {
                println!("{}", serde_json::to_string_pretty(&out)?);
            }
        }
    }
    Ok(())
}

fn pct(part: i64, total: i64) -> f64 {
    if total == 0 {
        0.0
    } else {
        100.0 * part as f64 / total as f64
    }
}

/// Lista conversa por conversa com dono, via e custo oficial — é a visão de conferência.
fn print_sessions(store: &Store, r: &aggregate::Report, f: &Filter, limit: usize) -> Result<()> {
    let ids: Vec<String> = r.by_session.iter().take(limit).map(|(s, _)| s.clone()).collect();
    let official = aggregate::official_costs(store, &ids, (f.from, f.to))?;
    // Dono e pasta de cada conversa: a via mostra se o dono foi declarado ou chutado.
    let mut st = store.conn.prepare(
        "SELECT via, cwd FROM usage_events WHERE session=?1 GROUP BY via, cwd ORDER BY (via='folder'), count(*) DESC LIMIT 1",
    )?;
    println!("\nPor conversa (tokens novos; custo oficial quando a conversa cabe inteira no período e o cost-state está completo)");
    println!("  {:<10} {:>10} {:>6} {:>9} {:>9} {:<12} {:<12} {}", "conversa", "novos", "req", "oficial", "tabela", "custo de", "dono", "projeto");
    for (s, sum) in r.by_session.iter().take(limit) {
        let (usd, usable) = official.get(s).copied().unwrap_or((0.0, false));
        let (via, cwd): (String, Option<String>) =
            st.query_row([s], |r| Ok((r.get(0)?, r.get(1)?))).unwrap_or_else(|_| ("?".into(), None));
        println!(
            "  {:<10} {:>10} {:>6} {:>9} {:>9} {:<12} {:<12} {}",
            &s[..8.min(s.len())],
            human(sum.tokens.new_tokens()),
            sum.requests,
            if usable { format!("{usd:.2}") } else { "-".into() },
            format!("{:.2}", sum.cost_usd),
            if usable { "cost-state" } else { "tabela" },
            via,
            cwd.unwrap_or_else(|| "?".into())
        );
    }
    Ok(())
}

fn print_report(r: &aggregate::Report, since: &str) {
    let t = &r.total.tokens;
    println!("Consumo ({since})  {} requisições, {} conversas", r.total.requests, r.sessions);
    println!(
        "  TOKENS NOVOS {}   (entrada {}  saída {} [thinking {}]  escrita de cache {} = 5m {} + 1h {})",
        human(t.new_tokens()),
        human(t.input),
        human(t.output),
        human(t.thinking),
        human(t.cache_write()),
        human(t.cache_write_5m),
        human(t.cache_write_1h)
    );
    println!(
        "  leitura de cache {}  ({:.1}x os tokens novos)  |  total processado {}",
        human(t.cache_read),
        if t.new_tokens() == 0 { 0.0 } else { t.cache_read as f64 / t.new_tokens() as f64 },
        human(t.processed())
    );
    println!("  acerto de cache {:.1}%  |  buscas web {}  fetches {}", r.cache_hit_ratio * 100.0, r.web_search, r.web_fetch);
    println!(
        "  custo US$ {:.2}  [{}]  — oficial US$ {:.2} em {} conversa(s), estimado US$ {:.2} em {}",
        r.cost.total_usd,
        r.cost.source.label(),
        r.cost.official_usd,
        r.cost.sessions_official,
        r.cost.estimated_usd,
        r.cost.sessions_estimated
    );
    let a = &r.attribution;
    println!(
        "  atribuição: {:.1}% dos tokens com dono declarado ({} req declaradas, {} estimadas pela pasta)",
        a.declared_ratio * 100.0,
        a.declared_requests,
        a.guessed_requests
    );
    if !r.by_identity.is_empty() {
        println!("\nPor identidade (quem realmente rodou)");
        for (i, s) in r.by_identity.iter().take(6) {
            println!(
                "  {:>10}  {:>5} req  conta {:<10} {}  {}",
                human(s.tokens.new_tokens()),
                s.requests,
                i.account,
                if i.declared { "declarado" } else { "estimado " },
                i.label
            );
        }
    }

    let av = &r.averages;
    println!("\nMédias (tokens novos)");
    println!("  por hora ativa {}  | por hora corrida {}  ({} h ativas)", humanf(av.per_active_hour), humanf(av.per_elapsed_hour), av.active_hours);
    println!("  por dia ativo {}  | por dia corrido {}  ({} dias ativos)", humanf(av.per_active_day), humanf(av.per_calendar_day), av.active_days);
    println!("  por semana {}  | por requisição {}  | por conversa {}", humanf(av.per_week), humanf(av.per_request), humanf(av.per_session));
    if let Some((h, v)) = &r.peaks.hour {
        println!("  pico hora: {h} ({})", human(*v));
    }
    if let Some((d, v)) = &r.peaks.day {
        println!("  pico dia: {d} ({})", human(*v));
    }

    println!("\nSérie (tokens novos)");
    let max = r.series.iter().map(|b| b.sum.tokens.new_tokens()).max().unwrap_or(1).max(1);
    for b in &r.series {
        let n = (b.sum.tokens.new_tokens() as f64 / max as f64 * 30.0).round() as usize;
        println!("  {:<22} {:>9}  {:<30} {:>4} req", b.label, human(b.sum.tokens.new_tokens()), "█".repeat(n), b.sum.requests);
    }

    let recent: Vec<_> = r.blocks.iter().rev().take(8).collect();
    if !recent.is_empty() {
        let anchored = r.blocks.iter().filter(|b| b.anchored).count();
        println!("\nBlocos de 5h ({} de {} ancorados no reset real da API)", anchored, r.blocks.len());
        for b in recent.into_iter().rev() {
            println!(
                "  {:<8} {} → {}  {:>9}  {:>4} req  {:.0} tok/min  [{}]{}",
                b.account,
                when(b.start),
                when(b.end),
                human(b.sum.tokens.new_tokens()),
                b.sum.requests,
                b.burn_per_min,
                if b.anchored { format!("real: {}", b.source) } else { "estimado".into() },
                b.projected_total.map(|p| format!("  ATIVO, previsão {}", human(p))).unwrap_or_default()
            );
        }
    }
    let top = |title: &str, v: &[(String, aggregate::Sum)], n: usize| {
        if v.is_empty() {
            return;
        }
        println!("\n{title}");
        for (k, s) in v.iter().take(n) {
            println!("  {:>9} novos  {:>5} req  US$ {:>7.2}  {}", human(s.tokens.new_tokens()), s.requests, s.cost_usd, k);
        }
    };
    top("Por conta", &r.by_account, 20);
    top("Por modelo", &r.by_model, 10);
    top("Por projeto", &r.by_project, 10);
    top("Conversas que mais consumiram", &r.by_session, 5);
    if !r.tools.is_empty() {
        let t: Vec<_> = r.tools.iter().take(10).map(|(n, c)| format!("{n} {c}")).collect();
        println!("\nFerramentas: {}", t.join(" · "));
    }
    println!("\nHeatmap (tokens novos por dia da semana × hora)");
    let hmax = r.heatmap.iter().flatten().copied().max().unwrap_or(1).max(1);
    const SHADES: [char; 5] = [' ', '░', '▒', '▓', '█'];
    println!("       {}", (0..24).map(|h| format!("{:<2}", h % 10)).collect::<String>());
    for (d, name) in ["seg", "ter", "qua", "qui", "sex", "sáb", "dom"].iter().enumerate() {
        let row: String = r.heatmap[d]
            .iter()
            .map(|v| {
                let i = if *v == 0 { 0 } else { 1 + ((*v as f64 / hmax as f64) * 3.0).round() as usize };
                format!("{} ", SHADES[i.min(4)])
            })
            .collect();
        println!("  {name}  {row}");
    }
}
