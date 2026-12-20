use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use switchboard_providers::{ClaudeConfig, CodexConfig, GeminiConfig};
use switchboard_store::Store;

/// Summary of files initialized by `swb init`.
#[derive(Debug, Clone)]
pub struct InitReport {
    pub dir: PathBuf,
    pub config_written: bool,
    pub token_written: bool,
    pub db_path: PathBuf,
}

/// Initialize `~/.switchboard/` (`0700`), random bearer token (`0600`), `config.toml`, and SQLite DB.
pub fn run_init(dir: &Path, force: bool) -> anyhow::Result<InitReport> {
    fs::create_dir_all(dir)?;
    set_dir_permissions(dir)?;

    let token_path = dir.join("token");
    let token_written = if !token_path.exists() || force {
        let token = generate_random_token()?;
        fs::write(&token_path, format!("{token}\n"))?;
        set_file_permissions(&token_path, 0o600)?;
        true
    } else {
        false
    };

    let config_path = dir.join("config.toml");
    let db_path = dir.join("switchboard.db");
    let config_written = if !config_path.exists() || force {
        let content = default_config_toml(&db_path);
        fs::write(&config_path, content)?;
        true
    } else {
        false
    };

    let _store = Store::open(&db_path)?;

    Ok(InitReport {
        dir: dir.to_path_buf(),
        config_written,
        token_written,
        db_path,
    })
}

/// Render default `config.toml` with `shadow_mode = true` and `laya.mode = "http"`.
pub fn default_config_toml(db_path: &Path) -> String {
    let gem = GeminiConfig::default();
    let codex = CodexConfig::default();
    let claude = ClaudeConfig::default();

    format!(
        r#"shadow_mode = true
bind = "127.0.0.1:4720"
db = "{}"

[laya]
mode = "http"
url = "http://127.0.0.1:8088"
timeout_ms = 250
temperature = 1.0
min_confidence = 0.60
min_margin = 0.15

[providers.gemini]
fast_model = "{}"
balanced_model = "{}"
deep_model = "{}"

[providers.codex]
fast_model = "{}"
balanced_model = "{}"
deep_model = "{}"

[providers.claude]
fast_model = "{}"
balanced_model = "{}"
deep_model = "{}"
"#,
        db_path.display(),
        gem.fast_model,
        gem.balanced_model,
        gem.deep_model,
        codex.fast_model,
        codex.balanced_model,
        codex.deep_model,
        claude.fast_model,
        claude.balanced_model,
        claude.deep_model,
    )
}

fn generate_random_token() -> anyhow::Result<String> {
    let mut entropy = [0u8; 32];
    if let Ok(mut f) = File::open("/dev/urandom") {
        f.read_exact(&mut entropy)?;
    } else {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let mut hasher = Sha256::new();
        hasher.update(nanos.to_le_bytes());
        entropy.copy_from_slice(&hasher.finalize());
    }

    let mut hex = String::with_capacity(64);
    for b in entropy {
        hex.push_str(&format!("{b:02x}"));
    }
    Ok(hex)
}

#[cfg(unix)]
fn set_dir_permissions(path: &Path) -> anyhow::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    Ok(())
}

#[cfg(not(unix))]
fn set_dir_permissions(_path: &Path) -> anyhow::Result<()> {
    Ok(())
}

#[cfg(unix)]
fn set_file_permissions(path: &Path, mode: u32) -> anyhow::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
    Ok(())
}

#[cfg(not(unix))]
fn set_file_permissions(_path: &Path, _mode: u32) -> anyhow::Result<()> {
    Ok(())
}
