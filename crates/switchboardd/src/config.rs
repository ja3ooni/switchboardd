use std::path::{Path, PathBuf};

use clap::Parser;
use serde::{Deserialize, Serialize};
use switchboard_providers::{ClaudeConfig, CodexConfig, GeminiConfig};

/// Default local TCP bind address for `switchboardd`.
pub const DEFAULT_BIND_ADDR: &str = "127.0.0.1:4720";
/// Default development bearer token when `SWITCHBOARD_TOKEN` is unset.
pub const DEFAULT_DEV_TOKEN: &str = "switchboard-dev-token";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum LayaMode {
    #[default]
    Http,
    Onnx,
    Candle,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LayaSection {
    pub mode: LayaMode,
    pub url: String,
    pub model_path: Option<PathBuf>,
    pub tokenizer_path: Option<PathBuf>,
    pub use_metal: bool,
    pub timeout_ms: u64,
    pub temperature: f64,
    pub min_confidence: f64,
    pub min_margin: f64,
    pub bearer_token_env: Option<String>,
}

impl Default for LayaSection {
    fn default() -> Self {
        Self {
            mode: LayaMode::Http,
            url: "http://127.0.0.1:8088".to_string(),
            model_path: None,
            tokenizer_path: None,
            use_metal: false,
            timeout_ms: 250,
            temperature: 1.0,
            min_confidence: 0.60,
            min_margin: 0.15,
            bearer_token_env: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct ProvidersSection {
    pub gemini: GeminiConfig,
    pub codex: CodexConfig,
    pub claude: ClaudeConfig,
}

/// Top-level `switchboard.toml` configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SwitchboardConfig {
    pub shadow_mode: bool,
    pub bind: String,
    pub socket: Option<PathBuf>,
    pub db: Option<PathBuf>,
    pub laya: LayaSection,
    pub providers: ProvidersSection,
}

impl Default for SwitchboardConfig {
    fn default() -> Self {
        Self {
            shadow_mode: true,
            bind: DEFAULT_BIND_ADDR.to_string(),
            socket: None,
            db: None,
            laya: LayaSection::default(),
            providers: ProvidersSection::default(),
        }
    }
}

impl SwitchboardConfig {
    /// Parse configuration from a TOML string.
    pub fn from_toml_str(content: &str) -> anyhow::Result<Self> {
        Ok(toml::from_str(content)?)
    }

    /// Load from `--config`, `~/.switchboard/config.toml`, `./switchboard.toml`, or defaults.
    pub fn load(explicit: Option<&Path>) -> anyhow::Result<Self> {
        if let Some(path) = explicit {
            let content = std::fs::read_to_string(path)?;
            return Self::from_toml_str(&content);
        }

        let user_cfg = default_config_path();
        if user_cfg.exists() {
            let content = std::fs::read_to_string(&user_cfg)?;
            return Self::from_toml_str(&content);
        }

        let local_cfg = Path::new("switchboard.toml");
        if local_cfg.exists() {
            let content = std::fs::read_to_string(local_cfg)?;
            return Self::from_toml_str(&content);
        }

        Ok(Self::default())
    }
}

#[derive(Debug, Clone, Parser)]
#[command(name = "switchboardd", about = "Switchboard advisory model router daemon")]
pub struct DaemonCli {
    /// Path to switchboard.toml configuration file.
    #[arg(long, env = "SWITCHBOARD_CONFIG")]
    pub config: Option<PathBuf>,

    /// TCP address to bind (overrides config; ignored if --socket is set).
    #[arg(long, env = "SWITCHBOARD_BIND")]
    pub bind: Option<String>,

    /// Optional Unix domain socket path (overrides config).
    #[arg(long, env = "SWITCHBOARD_SOCKET")]
    pub socket: Option<PathBuf>,

    /// Path to SQLite database file (overrides config).
    #[arg(long, env = "SWITCHBOARD_DB")]
    pub db: Option<PathBuf>,

    /// Bearer token for POST /v1/route authentication.
    #[arg(long, env = "SWITCHBOARD_TOKEN", default_value = DEFAULT_DEV_TOKEN)]
    pub token: String,

    /// Optional Laya HTTP sidecar URL (overrides config and selects http mode).
    #[arg(long, env = "SWITCHBOARD_LAYA_URL")]
    pub laya_url: Option<String>,

    /// Disable shadow mode (defaults to true).
    #[arg(long, default_value_t = false)]
    pub no_shadow: bool,
}

/// Resolve the default `~/.switchboard/config.toml` path.
pub fn default_config_path() -> PathBuf {
    home_dir().join(".switchboard").join("config.toml")
}

/// Resolve the default `~/.switchboard/switchboard.db` path.
pub fn default_db_path() -> PathBuf {
    home_dir().join(".switchboard").join("switchboard.db")
}

fn home_dir() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
}
