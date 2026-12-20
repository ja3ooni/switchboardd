use serde::Serialize;
use switchboard_store::DecisionRecord;

/// Aggregated statistics from `route_decisions`.
#[derive(Debug, Clone, Serialize)]
pub struct StatsSummary {
    pub total_turns: usize,
    pub abstention_rate: f64,
    pub escalation_rate: f64,
    pub fallback_rate: f64,
    pub fast_count: usize,
    pub balanced_count: usize,
    pub deep_count: usize,
    pub p50_latency_ms: i64,
    pub p95_latency_ms: i64,
}

/// Parse a relative duration like `24h`, `7d`, or `30m` into a `since_ms` epoch timestamp.
pub fn parse_since_ms(since: &str, now_ms: i64) -> anyhow::Result<i64> {
    let trimmed = since.trim();
    if trimmed.len() < 2 {
        anyhow::bail!("invalid --since duration: {since}");
    }
    let (num_str, unit) = trimmed.split_at(trimmed.len() - 1);
    let value: i64 = num_str
        .parse()
        .map_err(|_| anyhow::anyhow!("invalid --since number: {since}"))?;
    let unit_ms = match unit {
        "m" => 60_000,
        "h" => 3_600_000,
        "d" => 86_400_000,
        _ => anyhow::bail!("unsupported --since unit '{unit}' (use m, h, or d)"),
    };
    Ok(now_ms.saturating_sub(value.saturating_mul(unit_ms)))
}

/// Compute summary metrics from a slice of `DecisionRecord`.
pub fn compute_stats(records: &[DecisionRecord]) -> StatsSummary {
    let total = records.len();
    let mut abstained = 0usize;
    let mut escalated = 0usize;
    let mut fallback = 0usize;
    let mut fast_count = 0usize;
    let mut balanced_count = 0usize;
    let mut deep_count = 0usize;
    let mut latencies: Vec<i64> = Vec::with_capacity(total);

    for r in records {
        if r.abstained {
            abstained += 1;
        }
        if r.escalated {
            escalated += 1;
        }
        if !r.chosen_provider.is_empty() && r.chosen_provider != r.provider {
            fallback += 1;
        }
        match r.chosen_tier.as_str() {
            "fast" => fast_count += 1,
            "balanced" => balanced_count += 1,
            "deep" => deep_count += 1,
            _ => {}
        }
        latencies.push(r.latency_ms);
    }

    latencies.sort_unstable();
    let denom = total.max(1) as f64;

    StatsSummary {
        total_turns: total,
        abstention_rate: abstained as f64 / denom,
        escalation_rate: escalated as f64 / denom,
        fallback_rate: fallback as f64 / denom,
        fast_count,
        balanced_count,
        deep_count,
        p50_latency_ms: percentile_i64(&latencies, 0.50),
        p95_latency_ms: percentile_i64(&latencies, 0.95),
    }
}

fn percentile_i64(sorted: &[i64], p: f64) -> i64 {
    if sorted.is_empty() {
        return 0;
    }
    let idx = ((sorted.len() as f64 - 1.0) * p).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

/// Format `StatsSummary` as a compact table for stdout.
pub fn format_stats_table(stats: &StatsSummary) -> String {
    format!(
        "| Metric | Value |\n| --- | ---: |\n| Total turns | {} |\n| Abstention rate | {:.1}% |\n| Escalation rate | {:.1}% |\n| Fallback rate | {:.1}% |\n| Tier distribution (fast / balanced / deep) | {} / {} / {} |\n| Latency p50 / p95 (ms) | {} / {} |\n",
        stats.total_turns,
        stats.abstention_rate * 100.0,
        stats.escalation_rate * 100.0,
        stats.fallback_rate * 100.0,
        stats.fast_count,
        stats.balanced_count,
        stats.deep_count,
        stats.p50_latency_ms,
        stats.p95_latency_ms,
    )
}
