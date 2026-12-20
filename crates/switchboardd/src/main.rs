#![forbid(unsafe_code)]

use std::sync::Arc;

use clap::Parser;
use switchboard_core::{Classifier, Router as CoreRouter};
use switchboard_laya::{HttpLayaClient, LayaClientConfig, PreRouterStripper};
use switchboard_providers::ProviderRegistry;
use switchboard_store::Store;
use switchboardd::config::{default_db_path, DaemonCli, LayaMode, SwitchboardConfig};
use switchboardd::server::{build_router, AppState};
use tokio::net::{TcpListener, UnixListener};
use tracing::info;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let cli = DaemonCli::parse();
    let mut cfg = SwitchboardConfig::load(cli.config.as_deref())?;

    if let Some(bind) = cli.bind {
        cfg.bind = bind;
    }
    if cli.socket.is_some() {
        cfg.socket = cli.socket;
    }
    if cli.db.is_some() {
        cfg.db = cli.db;
    }
    if let Some(url) = cli.laya_url {
        cfg.laya.url = url;
        cfg.laya.mode = LayaMode::Http;
    }
    if cli.no_shadow {
        cfg.shadow_mode = false;
    }

    let db_path = cfg.db.clone().unwrap_or_else(default_db_path);
    let store = Arc::new(Store::open(&db_path)?);

    let classifier = build_classifier(&cfg)?;

    let router = Arc::new(CoreRouter::new(classifier, cfg.laya.min_confidence));
    let providers = Arc::new(ProviderRegistry::from_configs(
        cfg.providers.gemini,
        cfg.providers.codex,
        cfg.providers.claude,
    ));
    let state = Arc::new(AppState {
        router,
        store,
        providers,
        bearer_token: cli.token,
        shadow_mode: cfg.shadow_mode,
    });

    let app = build_router(state);

    if let Some(socket_path) = cfg.socket {
        if let Some(parent) = socket_path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        if socket_path.exists() {
            std::fs::remove_file(&socket_path)?;
        }
        let listener = UnixListener::bind(&socket_path)?;
        info!(socket = %socket_path.display(), "switchboardd listening on unix socket");
        axum::serve(listener, app).await?;
    } else {
        let listener = TcpListener::bind(&cfg.bind).await?;
        info!(addr = %cfg.bind, "switchboardd listening on tcp");
        axum::serve(listener, app).await?;
    }

    Ok(())
}

fn build_classifier(cfg: &SwitchboardConfig) -> anyhow::Result<Arc<dyn Classifier>> {
    match cfg.laya.mode {
        LayaMode::Http => {
            if cfg.laya.url.trim().is_empty() {
                anyhow::bail!("laya.url must be configured and non-empty");
            }
            Ok(Arc::new(HttpLayaClient::new(
                LayaClientConfig {
                    endpoint_url: cfg.laya.url.clone(),
                    timeout_ms: cfg.laya.timeout_ms,
                    bearer_token_env: cfg.laya.bearer_token_env.clone(),
                    temperature: cfg.laya.temperature,
                    confidence_threshold: cfg.laya.min_confidence,
                    margin_threshold: cfg.laya.min_margin,
                },
                PreRouterStripper::default(),
            )))
        }
        LayaMode::Onnx => {
            #[cfg(feature = "local-onnx")]
            {
                let model_path = cfg
                    .laya
                    .model_path
                    .clone()
                    .ok_or_else(|| anyhow::anyhow!("laya.model_path is required for onnx mode"))?;
                let tokenizer_path = cfg.laya.tokenizer_path.clone().ok_or_else(|| {
                    anyhow::anyhow!("laya.tokenizer_path is required for onnx mode")
                })?;
                let client = switchboard_laya::OnnxLayaClient::load(
                    switchboard_laya::OnnxLayaConfig {
                        model_path,
                        tokenizer_path,
                        temperature: cfg.laya.temperature,
                        confidence_threshold: cfg.laya.min_confidence,
                        margin_threshold: cfg.laya.min_margin,
                        max_seq_len: 512,
                    },
                    PreRouterStripper::default(),
                )?;
                Ok(Arc::new(client))
            }
            #[cfg(not(feature = "local-onnx"))]
            {
                anyhow::bail!(
                    "switchboardd was built without 'local-onnx'; rebuild with `--features local-onnx`"
                )
            }
        }
        LayaMode::Candle => {
            #[cfg(feature = "local-candle")]
            {
                let model_path = cfg.laya.model_path.clone().ok_or_else(|| {
                    anyhow::anyhow!("laya.model_path is required for candle mode")
                })?;
                let tokenizer_path = cfg.laya.tokenizer_path.clone().ok_or_else(|| {
                    anyhow::anyhow!("laya.tokenizer_path is required for candle mode")
                })?;
                let client = switchboard_laya::CandleLayaClient::load(
                    switchboard_laya::CandleLayaConfig {
                        model_path,
                        tokenizer_path,
                        use_metal: cfg.laya.use_metal,
                        temperature: cfg.laya.temperature,
                        confidence_threshold: cfg.laya.min_confidence,
                        margin_threshold: cfg.laya.min_margin,
                        max_seq_len: 512,
                    },
                    PreRouterStripper::default(),
                )?;
                Ok(Arc::new(client))
            }
            #[cfg(not(feature = "local-candle"))]
            {
                anyhow::bail!(
                    "switchboardd was built without 'local-candle'; rebuild with `--features local-candle`"
                )
            }
        }
    }
}
