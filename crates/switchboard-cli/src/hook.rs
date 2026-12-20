use std::path::Path;
use std::time::Duration;

use serde_json::json;
use switchboard_core::RouteRequest;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;

/// Fail-open JSON output when `switchboardd` is unreachable.
pub const FAIL_OPEN_JSON: &str = r#"{"model":null,"abstained":true,"reason":"daemon_unreachable"}"#;

/// Options for executing `swb hook`.
pub struct HookOptions<'a> {
    pub socket: Option<&'a Path>,
    pub url: &'a str,
    pub token: &'a str,
    pub request: &'a RouteRequest,
}

/// Call `switchboardd` (over Unix socket if provided, else HTTP) and return single-line JSON.
/// Never returns an error when the daemon is unreachable; fails open with `FAIL_OPEN_JSON`.
pub async fn execute_hook(opts: HookOptions<'_>) -> String {
    let result = match opts.socket {
        Some(sock) => post_unix_socket(sock, opts.token, opts.request).await,
        None => post_http(opts.url, opts.token, opts.request).await,
    };

    match result {
        Ok(json_line) => json_line,
        Err(_) => FAIL_OPEN_JSON.to_string(),
    }
}

async fn post_http(url: &str, token: &str, req: &RouteRequest) -> anyhow::Result<String> {
    let endpoint = format!("{}/v1/route", url.trim_end_matches('/'));
    let client = reqwest::Client::builder()
        .timeout(Duration::from_millis(500))
        .build()?;

    let resp = client
        .post(&endpoint)
        .bearer_auth(token)
        .json(req)
        .send()
        .await?;

    if !resp.status().is_success() {
        anyhow::bail!("daemon returned {}", resp.status());
    }

    let val: serde_json::Value = resp.json().await?;
    Ok(serde_json::to_string(&val)?)
}

async fn post_unix_socket(
    socket_path: &Path,
    token: &str,
    req: &RouteRequest,
) -> anyhow::Result<String> {
    let body = serde_json::to_string(req)?;
    let http_req = format!(
        "POST /v1/route HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer {token}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );

    let mut stream =
        tokio::time::timeout(Duration::from_millis(500), UnixStream::connect(socket_path))
            .await??;
    stream.write_all(http_req.as_bytes()).await?;
    stream.shutdown().await?;

    let mut raw = Vec::new();
    tokio::time::timeout(Duration::from_millis(500), stream.read_to_end(&mut raw)).await??;
    let text = String::from_utf8(raw)?;

    let (head, resp_body) = text
        .split_once("\r\n\r\n")
        .ok_or_else(|| anyhow::anyhow!("malformed HTTP response"))?;

    let status_line = head.lines().next().unwrap_or_default();
    if !status_line.contains(" 200 ") {
        anyhow::bail!("daemon returned {status_line}");
    }

    let val: serde_json::Value = serde_json::from_str(resp_body.trim())
        .unwrap_or_else(|_| json!({"model":null,"abstained":true,"reason":"daemon_unreachable"}));
    Ok(serde_json::to_string(&val)?)
}
