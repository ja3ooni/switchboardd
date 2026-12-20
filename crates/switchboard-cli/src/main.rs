#![forbid(unsafe_code)]

use std::io::Read;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use clap::{Parser, Subcommand, ValueEnum};
use switchboard_cli::doctor::{run_doctor, DoctorOptions};
use switchboard_cli::eval::{
    build_eval_classifier, format_markdown_table, parse_eval_jsonl, run_eval, EvalClassifierConfig,
    EvalLayaMode,
};
use switchboard_cli::hook::{execute_hook, HookOptions};
use switchboard_cli::init::run_init;
use switchboard_cli::stats::{compute_stats, format_stats_table, parse_since_ms};
use switchboard_core::router::DEFAULT_CONFIDENCE_THRESHOLD;
use switchboard_core::{Effort, RouteRequest, Tier, TurnKind};
use switchboard_store::Store;

#[derive(Debug, Parser)]
#[command(name = "swb", about = "Switchboard advisory router CLI")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Send a test routing request to switchboardd and print the decision.
    RouteCheck {
        #[arg(long, env = "SWITCHBOARD_URL", default_value = "http://127.0.0.1:4720")]
        url: String,
        #[arg(long, env = "SWITCHBOARD_TOKEN", default_value = "switchboard-dev-token")]
        token: String,
        #[arg(long, default_value = "cli-session")]
        session_id: String,
        #[arg(long, default_value = "gemini")]
        provider: String,
        #[arg(long, value_enum, default_value_t = TurnKindArg::UserTurn)]
        turn_kind: TurnKindArg,
        #[arg(long)]
        task: String,
        #[arg(long, value_enum)]
        pin: Option<TierArg>,
        #[arg(long, default_value_t = 0)]
        retry_count: u32,
    },
    /// Tail recent routing decisions from the SQLite audit log.
    Tail {
        #[arg(long, env = "SWITCHBOARD_DB")]
        db: Option<PathBuf>,
        #[arg(long, default_value_t = 20)]
        limit: usize,
        #[arg(long, default_value_t = false)]
        json: bool,
    },
    /// Replay a JSONL dataset across routing strategies and print metrics.
    Eval {
        #[arg(long)]
        input: PathBuf,
        #[arg(long)]
        out: Option<PathBuf>,
        #[arg(long, value_enum, default_value_t = EvalLayaMode::Http)]
        laya_mode: EvalLayaMode,
        #[arg(long, env = "SWITCHBOARD_LAYA_URL")]
        laya_url: Option<String>,
        #[arg(long)]
        model_path: Option<PathBuf>,
        #[arg(long)]
        tokenizer_path: Option<PathBuf>,
        #[arg(long, default_value_t = false)]
        use_metal: bool,
        #[arg(long, default_value_t = 1.0)]
        temperature: f64,
        #[arg(long, default_value_t = DEFAULT_CONFIDENCE_THRESHOLD)]
        min_confidence: f64,
        #[arg(long, default_value_t = 0.15)]
        min_margin: f64,
    },
    /// Pre-turn advisory hook: prints single-line JSON and fails open if switchboardd is down.
    Hook {
        #[arg(long, default_value = "gemini")]
        provider: String,
        #[arg(long)]
        session: String,
        #[arg(long, value_enum, default_value_t = TurnKindArg::UserTurn)]
        turn_kind: TurnKindArg,
        #[arg(long)]
        text: Option<String>,
        #[arg(long, env = "SWITCHBOARD_SOCKET")]
        socket: Option<PathBuf>,
        #[arg(long, env = "SWITCHBOARD_URL", default_value = "http://127.0.0.1:4720")]
        url: String,
        #[arg(long, env = "SWITCHBOARD_TOKEN", default_value = "switchboard-dev-token")]
        token: String,
        #[arg(long, default_value_t = false)]
        provider_unavailable: bool,
    },
    /// Initialize ~/.switchboard/ config, token, and SQLite database.
    Init {
        #[arg(long)]
        dir: Option<PathBuf>,
        #[arg(long, default_value_t = false)]
        force: bool,
    },
    /// Run health and configuration diagnostics.
    Doctor {
        #[arg(long)]
        dir: Option<PathBuf>,
        #[arg(long, env = "SWITCHBOARD_URL", default_value = "http://127.0.0.1:4720")]
        url: String,
    },
    /// Pin an explicit model and effort for a session.
    Pin {
        #[arg(long)]
        session: String,
        #[arg(long)]
        model: String,
        #[arg(long, value_enum, default_value_t = EffortArg::Medium)]
        effort: EffortArg,
        #[arg(long, env = "SWITCHBOARD_DB")]
        db: Option<PathBuf>,
    },
    /// Clear a session's user pin.
    Unpin {
        #[arg(long)]
        session: String,
        #[arg(long, env = "SWITCHBOARD_DB")]
        db: Option<PathBuf>,
    },
    /// Show aggregated routing statistics from SQLite.
    Stats {
        #[arg(long, default_value = "24h")]
        since: String,
        #[arg(long, env = "SWITCHBOARD_DB")]
        db: Option<PathBuf>,
    },
}

#[derive(Debug, Clone, Copy, ValueEnum)]
#[value(rename_all = "snake_case")]
enum EffortArg {
    Low,
    Medium,
    High,
}

impl From<EffortArg> for Effort {
    fn from(value: EffortArg) -> Self {
        match value {
            EffortArg::Low => Effort::Low,
            EffortArg::Medium => Effort::Medium,
            EffortArg::High => Effort::High,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
#[value(rename_all = "snake_case")]
enum TurnKindArg {
    #[value(alias = "user-turn")]
    UserTurn,
    #[value(alias = "tool-continuation")]
    ToolContinuation,
    #[value(alias = "error-retry")]
    ErrorRetry,
}

impl From<TurnKindArg> for TurnKind {
    fn from(value: TurnKindArg) -> Self {
        match value {
            TurnKindArg::UserTurn => TurnKind::UserTurn,
            TurnKindArg::ToolContinuation => TurnKind::ToolContinuation,
            TurnKindArg::ErrorRetry => TurnKind::ErrorRetry,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum TierArg {
    Fast,
    Balanced,
    Deep,
}

impl From<TierArg> for Tier {
    fn from(value: TierArg) -> Self {
        match value {
            TierArg::Fast => Tier::Fast,
            TierArg::Balanced => Tier::Balanced,
            TierArg::Deep => Tier::Deep,
        }
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();

    match cli.command {
        Command::RouteCheck {
            url,
            token,
            session_id,
            provider,
            turn_kind,
            task,
            pin,
            retry_count,
        } => {
            let req = RouteRequest {
                session_id,
                provider,
                turn_kind: turn_kind.into(),
                task_text: task,
                user_pin: pin.map(Into::into),
                retry_count,
                provider_unavailable: false,
            };
            let endpoint = format!("{}/v1/route", url.trim_end_matches('/'));
            let client = reqwest::Client::new();
            let resp = client
                .post(&endpoint)
                .bearer_auth(token)
                .json(&req)
                .send()
                .await?;

            let status = resp.status();
            let body: serde_json::Value = resp.json().await?;
            println!("{}", serde_json::to_string_pretty(&body)?);
            if !status.is_success() {
                anyhow::bail!("switchboardd returned HTTP {status}");
            }
        }
        Command::Tail { db, limit, json } => {
            let db_path = db.unwrap_or_else(default_db_path);
            let store = Store::open(&db_path)?;
            let records = store.tail_decisions(limit)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&records)?);
            } else if records.is_empty() {
                println!("No routing decisions recorded in {}", db_path.display());
            } else {
                for r in records {
                    let conf_str = r
                        .laya_confidence
                        .map_or_else(|| "none".to_string(), |c| format!("{c:.2}"));
                    println!(
                        "[{}] session={} provider={} turn={} tier={} effort={} model={} conf={} abstained={} escalated={} shadow={} reason={}",
                        r.created_at_ms,
                        r.session_id,
                        r.provider,
                        r.turn_kind,
                        r.chosen_tier,
                        r.chosen_effort,
                        r.chosen_model,
                        conf_str,
                        r.abstained,
                        r.escalated,
                        r.shadow_mode,
                        r.reason
                    );
                }
            }
        }
        Command::Eval {
            input,
            out,
            laya_mode,
            laya_url,
            model_path,
            tokenizer_path,
            use_metal,
            temperature,
            min_confidence,
            min_margin,
        } => {
            let classifier = build_eval_classifier(&EvalClassifierConfig {
                mode: laya_mode,
                laya_url,
                model_path,
                tokenizer_path,
                use_metal,
                temperature,
                min_confidence,
                min_margin,
            })?;
            let content = std::fs::read_to_string(&input)?;
            let rows = parse_eval_jsonl(&content)?;
            let report = run_eval(&rows, classifier, min_confidence).await?;
            print!("{}", format_markdown_table(&report));
            if let Some(out_path) = out {
                if let Some(parent) = out_path.parent() {
                    if !parent.as_os_str().is_empty() {
                        std::fs::create_dir_all(parent)?;
                    }
                }
                std::fs::write(&out_path, serde_json::to_string_pretty(&report)?)?;
            }
        }
        Command::Hook {
            provider,
            session,
            turn_kind,
            text,
            socket,
            url,
            token,
            provider_unavailable,
        } => {
            let task_text = match text {
                Some(t) => t,
                None => {
                    let mut buf = String::new();
                    std::io::stdin().read_to_string(&mut buf)?;
                    buf
                }
            };
            let req = RouteRequest {
                session_id: session,
                provider,
                turn_kind: turn_kind.into(),
                task_text,
                user_pin: None,
                retry_count: 0,
                provider_unavailable,
            };
            let out = execute_hook(HookOptions {
                socket: socket.as_deref(),
                url: &url,
                token: &token,
                request: &req,
            })
            .await;
            println!("{out}");
        }
        Command::Init { dir, force } => {
            let target = dir.unwrap_or_else(default_switchboard_dir);
            let report = run_init(&target, force)?;
            println!(
                "Initialized {} (config_written={}, token_written={}, db={})",
                report.dir.display(),
                report.config_written,
                report.token_written,
                report.db_path.display()
            );
        }
        Command::Doctor { dir, url } => {
            let base = dir.unwrap_or_else(default_switchboard_dir);
            let report = run_doctor(DoctorOptions {
                config_path: base.join("config.toml"),
                token_path: base.join("token"),
                db_path: base.join("switchboard.db"),
                daemon_url: url,
            })
            .await;
            print!("{}", report.format_table());
            if report.has_critical_failure() {
                anyhow::bail!("doctor reported critical failures");
            }
        }
        Command::Pin {
            session,
            model,
            effort,
            db,
        } => {
            let store = Store::open(&db.unwrap_or_else(default_db_path))?;
            store.pin_session(&session, &model, effort.into(), current_time_ms())?;
            println!("Pinned session '{session}' to model '{model}'");
        }
        Command::Unpin { session, db } => {
            let store = Store::open(&db.unwrap_or_else(default_db_path))?;
            store.unpin_session(&session, current_time_ms())?;
            println!("Unpinned session '{session}'");
        }
        Command::Stats { since, db } => {
            let store = Store::open(&db.unwrap_or_else(default_db_path))?;
            let since_ms = parse_since_ms(&since, current_time_ms())?;
            let records = store.decisions_since(since_ms)?;
            let summary = compute_stats(&records);
            print!("{}", format_stats_table(&summary));
        }
    }

    Ok(())
}

fn default_switchboard_dir() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".switchboard")
}

fn default_db_path() -> PathBuf {
    default_switchboard_dir().join("switchboard.db")
}

fn current_time_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
