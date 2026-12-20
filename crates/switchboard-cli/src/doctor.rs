use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;
use switchboard_providers::{ClaudeConfig, CodexConfig, GeminiConfig};
use switchboard_store::Store;

/// Individual diagnostic check outcome.
#[derive(Debug, Clone)]
pub struct DoctorCheck {
    pub name: String,
    pub ok: bool,
    pub critical: bool,
    pub detail: String,
}

/// Full diagnostic report from `swb doctor`.
#[derive(Debug, Clone)]
pub struct DoctorReport {
    pub checks: Vec<DoctorCheck>,
}

impl DoctorReport {
    pub fn has_critical_failure(&self) -> bool {
        self.checks.iter().any(|c| !c.ok && c.critical)
    }

    pub fn format_table(&self) -> String {
        let mut out = String::new();
        for c in &self.checks {
            let status = if c.ok {
                "PASS"
            } else if c.critical {
                "FAIL"
            } else {
                "WARN"
            };
            out.push_str(&format!("[{status}] {}: {}\n", c.name, c.detail));
        }
        out
    }
}

/// Options for `run_doctor`.
pub struct DoctorOptions {
    pub config_path: PathBuf,
    pub token_path: PathBuf,
    pub db_path: PathBuf,
    pub daemon_url: String,
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
struct ParsedConfig {
    laya: ParsedLaya,
    providers: ParsedProviders,
}

#[derive(Debug, Deserialize)]
#[serde(default)]
struct ParsedLaya {
    mode: String,
    url: String,
}

impl Default for ParsedLaya {
    fn default() -> Self {
        Self {
            mode: "http".to_string(),
            url: "http://127.0.0.1:8088".to_string(),
        }
    }
}

#[derive(Debug, Deserialize, Default)]
#[serde(default)]
struct ParsedProviders {
    gemini: GeminiConfig,
    codex: CodexConfig,
    claude: ClaudeConfig,
}

/// Execute all diagnostic checks for `swb doctor`.
pub async fn run_doctor(opts: DoctorOptions) -> DoctorReport {
    let mut checks = Vec::new();
    let parsed = check_config(&opts.config_path, &mut checks);
    check_token_permissions(&opts.token_path, &mut checks);
    check_sqlite(&opts.db_path, &mut checks);
    check_providers(&parsed.providers, &mut checks);
    check_daemon_health(&opts.daemon_url, &mut checks).await;

    if parsed.laya.mode == "http" {
        check_laya_reachability(&parsed.laya.url, &mut checks).await;
    } else {
        checks.push(DoctorCheck {
            name: "laya_endpoint".to_string(),
            ok: true,
            critical: false,
            detail: format!("skipped (laya.mode = {})", parsed.laya.mode),
        });
    }

    DoctorReport { checks }
}

fn check_config(path: &Path, checks: &mut Vec<DoctorCheck>) -> ParsedConfig {
    if !path.exists() {
        checks.push(DoctorCheck {
            name: "config".to_string(),
            ok: false,
            critical: true,
            detail: format!("missing {} (run `swb init`)", path.display()),
        });
        return ParsedConfig::default();
    }

    match std::fs::read_to_string(path).and_then(|s| {
        toml::from_str::<ParsedConfig>(&s)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
    }) {
        Ok(cfg) => {
            checks.push(DoctorCheck {
                name: "config".to_string(),
                ok: true,
                critical: true,
                detail: format!("parsed {}", path.display()),
            });
            cfg
        }
        Err(err) => {
            checks.push(DoctorCheck {
                name: "config".to_string(),
                ok: false,
                critical: true,
                detail: format!("failed to parse {}: {err}", path.display()),
            });
            ParsedConfig::default()
        }
    }
}

#[cfg(unix)]
fn check_token_permissions(path: &Path, checks: &mut Vec<DoctorCheck>) {
    use std::os::unix::fs::PermissionsExt;
    match std::fs::metadata(path) {
        Ok(meta) => {
            let mode = meta.permissions().mode() & 0o777;
            let ok = mode == 0o600;
            checks.push(DoctorCheck {
                name: "token_permissions".to_string(),
                ok,
                critical: false,
                detail: format!("{} mode {:04o} (expected 0600)", path.display(), mode),
            });
        }
        Err(err) => {
            checks.push(DoctorCheck {
                name: "token_permissions".to_string(),
                ok: false,
                critical: false,
                detail: format!("{}: {err}", path.display()),
            });
        }
    }
}

#[cfg(not(unix))]
fn check_token_permissions(path: &Path, checks: &mut Vec<DoctorCheck>) {
    checks.push(DoctorCheck {
        name: "token_permissions".to_string(),
        ok: path.exists(),
        critical: false,
        detail: format!("exists={}", path.exists()),
    });
}

fn check_sqlite(path: &Path, checks: &mut Vec<DoctorCheck>) {
    match Store::open(path) {
        Ok(store) => {
            let wal = store.journal_mode().unwrap_or_default();
            let ver = store.schema_version().unwrap_or(0);
            let ok = wal.eq_ignore_ascii_case("wal") && ver >= 2;
            checks.push(DoctorCheck {
                name: "sqlite".to_string(),
                ok,
                critical: true,
                detail: format!("journal_mode={wal}, schema_version={ver}"),
            });
        }
        Err(err) => {
            checks.push(DoctorCheck {
                name: "sqlite".to_string(),
                ok: false,
                critical: true,
                detail: format!("failed to open {}: {err}", path.display()),
            });
        }
    }
}

fn check_providers(providers: &ParsedProviders, checks: &mut Vec<DoctorCheck>) {
    let valid = !providers.gemini.fast_model.is_empty()
        && !providers.gemini.balanced_model.is_empty()
        && !providers.gemini.deep_model.is_empty()
        && !providers.codex.fast_model.is_empty()
        && !providers.codex.balanced_model.is_empty()
        && !providers.codex.deep_model.is_empty()
        && !providers.claude.fast_model.is_empty()
        && !providers.claude.balanced_model.is_empty()
        && !providers.claude.deep_model.is_empty();

    checks.push(DoctorCheck {
        name: "providers".to_string(),
        ok: valid,
        critical: true,
        detail: if valid {
            "gemini, codex, claude model maps configured".to_string()
        } else {
            "one or more provider model strings are empty".to_string()
        },
    });
}

async fn check_daemon_health(url: &str, checks: &mut Vec<DoctorCheck>) {
    let endpoint = format!("{}/health", url.trim_end_matches('/'));
    let client = reqwest::Client::builder()
        .timeout(Duration::from_millis(500))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());

    match client.get(&endpoint).send().await {
        Ok(resp) if resp.status().is_success() => {
            checks.push(DoctorCheck {
                name: "switchboardd_health".to_string(),
                ok: true,
                critical: false,
                detail: format!("{endpoint} -> {}", resp.status()),
            });
        }
        Ok(resp) => {
            checks.push(DoctorCheck {
                name: "switchboardd_health".to_string(),
                ok: false,
                critical: false,
                detail: format!("{endpoint} returned {}", resp.status()),
            });
        }
        Err(err) => {
            checks.push(DoctorCheck {
                name: "switchboardd_health".to_string(),
                ok: false,
                critical: false,
                detail: format!("unreachable ({endpoint}): {err}"),
            });
        }
    }
}

async fn check_laya_reachability(url: &str, checks: &mut Vec<DoctorCheck>) {
    let endpoint = format!("{}/health", url.trim_end_matches('/'));
    let client = reqwest::Client::builder()
        .timeout(Duration::from_millis(500))
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());

    match client.get(&endpoint).send().await {
        Ok(resp) if resp.status().is_success() => {
            checks.push(DoctorCheck {
                name: "laya_endpoint".to_string(),
                ok: true,
                critical: true,
                detail: format!("{endpoint} -> {}", resp.status()),
            });
        }
        Ok(resp) => {
            checks.push(DoctorCheck {
                name: "laya_endpoint".to_string(),
                ok: false,
                critical: true,
                detail: format!("{endpoint} returned {}", resp.status()),
            });
        }
        Err(err) => {
            checks.push(DoctorCheck {
                name: "laya_endpoint".to_string(),
                ok: false,
                critical: true,
                detail: format!("unreachable ({endpoint}): {err}"),
            });
        }
    }
}
