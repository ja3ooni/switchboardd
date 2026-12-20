use std::path::Path;
use std::sync::Mutex;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use switchboard_core::{Effort, SessionState, Tier};
use thiserror::Error;

/// Errors produced by `switchboard-store`.
#[derive(Debug, Error)]
pub enum StoreError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("mutex poisoned")]
    Poisoned,
    #[error("invalid stored enum value: {0}")]
    InvalidValue(String),
}

/// Append-only audit record for a routing decision.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DecisionRecord {
    pub id: Option<i64>,
    pub session_id: String,
    pub provider: String,
    pub turn_kind: String,
    pub prompt_hash: String,
    pub laya_tier: Option<String>,
    pub laya_confidence: Option<f64>,
    pub abstained: bool,
    pub chosen_provider: String,
    pub chosen_tier: String,
    pub chosen_effort: String,
    pub chosen_model: String,
    pub escalated: bool,
    pub shadow_mode: bool,
    pub latency_ms: i64,
    pub outcome_ok: Option<bool>,
    pub reason: String,
    pub created_at_ms: i64,
}

/// Compute lowercase hex SHA-256 hash of `task_text`.
pub fn hash_prompt(task_text: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(task_text.as_bytes());
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

/// Thread-safe SQLite WAL store for sticky sessions and routing audit logs.
pub struct Store {
    conn: Mutex<Connection>,
}

impl Store {
    /// Open (and initialize if needed) a SQLite store at `path`.
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let conn = Connection::open(path)?;
        let store = Self {
            conn: Mutex::new(conn),
        };
        store.init()?;
        Ok(store)
    }

    /// Open an in-memory SQLite store (for testing).
    pub fn open_in_memory() -> Result<Self, StoreError> {
        let conn = Connection::open_in_memory()?;
        let store = Self {
            conn: Mutex::new(conn),
        };
        store.init()?;
        Ok(store)
    }

    fn init(&self) -> Result<(), StoreError> {
        let conn = self.conn.lock().map_err(|_| StoreError::Poisoned)?;
        crate::migrations::init_schema(&conn)
    }

    /// Query the current SQLite `journal_mode` pragma.
    pub fn journal_mode(&self) -> Result<String, StoreError> {
        let conn = self.conn.lock().map_err(|_| StoreError::Poisoned)?;
        let mode: String = conn.query_row("PRAGMA journal_mode;", [], |row| row.get(0))?;
        Ok(mode)
    }

    /// Query the current SQLite `user_version` pragma.
    pub fn schema_version(&self) -> Result<i64, StoreError> {
        let conn = self.conn.lock().map_err(|_| StoreError::Poisoned)?;
        let ver: i64 = conn.query_row("PRAGMA user_version;", [], |row| row.get(0))?;
        Ok(ver)
    }

    /// Fetch sticky session state by `session_id`.
    pub fn get_session(&self, session_id: &str) -> Result<Option<SessionState>, StoreError> {
        let conn = self.conn.lock().map_err(|_| StoreError::Poisoned)?;
        let row = conn
            .query_row(
                "SELECT session_id, sticky_tier, sticky_effort, pinned_by_user, updated_at_ms
                 FROM sessions WHERE session_id = ?1",
                params![session_id],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, Option<String>>(3)?,
                        r.get::<_, i64>(4)?,
                    ))
                },
            )
            .optional()?;

        match row {
            Some((id, tier_s, effort_s, pinned_by_user, updated_at_ms)) => Ok(Some(SessionState {
                session_id: id,
                sticky_tier: parse_tier(&tier_s)?,
                sticky_effort: parse_effort(&effort_s)?,
                pinned_by_user,
                updated_at_ms,
            })),
            None => Ok(None),
        }
    }

    /// Insert or update sticky session state.
    pub fn upsert_session(&self, state: &SessionState, provider: &str) -> Result<(), StoreError> {
        let conn = self.conn.lock().map_err(|_| StoreError::Poisoned)?;
        conn.execute(
            "INSERT INTO sessions (session_id, provider, sticky_tier, sticky_effort, pinned_by_user, updated_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(session_id) DO UPDATE SET
                provider = excluded.provider,
                sticky_tier = excluded.sticky_tier,
                sticky_effort = excluded.sticky_effort,
                pinned_by_user = excluded.pinned_by_user,
                updated_at_ms = excluded.updated_at_ms",
            params![
                state.session_id,
                provider,
                state.sticky_tier.as_str(),
                state.sticky_effort.as_str(),
                state.pinned_by_user,
                state.updated_at_ms,
            ],
        )?;
        Ok(())
    }

    /// Pin an explicit model and effort for a session.
    pub fn pin_session(
        &self,
        session_id: &str,
        model: &str,
        effort: Effort,
        updated_at_ms: i64,
    ) -> Result<(), StoreError> {
        let conn = self.conn.lock().map_err(|_| StoreError::Poisoned)?;
        conn.execute(
            "INSERT INTO sessions (session_id, provider, sticky_tier, sticky_effort, pinned_by_user, updated_at_ms)
             VALUES (?1, 'pinned', 'balanced', ?2, ?3, ?4)
             ON CONFLICT(session_id) DO UPDATE SET
                sticky_effort = excluded.sticky_effort,
                pinned_by_user = excluded.pinned_by_user,
                updated_at_ms = excluded.updated_at_ms",
            params![session_id, effort.as_str(), model, updated_at_ms],
        )?;
        Ok(())
    }

    /// Clear `pinned_by_user` for a session.
    pub fn unpin_session(&self, session_id: &str, updated_at_ms: i64) -> Result<(), StoreError> {
        let conn = self.conn.lock().map_err(|_| StoreError::Poisoned)?;
        conn.execute(
            "UPDATE sessions SET pinned_by_user = NULL, updated_at_ms = ?2 WHERE session_id = ?1",
            params![session_id, updated_at_ms],
        )?;
        Ok(())
    }

    /// Append a routing decision to the `route_decisions` audit log.
    pub fn insert_decision(&self, record: &DecisionRecord) -> Result<i64, StoreError> {
        let conn = self.conn.lock().map_err(|_| StoreError::Poisoned)?;
        conn.execute(
            "INSERT INTO route_decisions (
                session_id, provider, turn_kind, prompt_hash,
                laya_tier, laya_confidence, abstained,
                chosen_provider, chosen_tier, chosen_effort, chosen_model,
                escalated, shadow_mode, latency_ms, outcome_ok,
                reason, created_at_ms
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
            params![
                record.session_id,
                record.provider,
                record.turn_kind,
                record.prompt_hash,
                record.laya_tier,
                record.laya_confidence,
                i32::from(record.abstained),
                record.chosen_provider,
                record.chosen_tier,
                record.chosen_effort,
                record.chosen_model,
                i32::from(record.escalated),
                i32::from(record.shadow_mode),
                record.latency_ms,
                record.outcome_ok.map(i32::from),
                record.reason,
                record.created_at_ms,
            ],
        )?;
        Ok(conn.last_insert_rowid())
    }

    /// Return the most recent `limit` routing decisions ordered newest-first.
    pub fn tail_decisions(&self, limit: usize) -> Result<Vec<DecisionRecord>, StoreError> {
        let conn = self.conn.lock().map_err(|_| StoreError::Poisoned)?;
        let mut stmt = conn.prepare(
            "SELECT id, session_id, provider, turn_kind, prompt_hash,
                    laya_tier, laya_confidence, abstained,
                    chosen_provider, chosen_tier, chosen_effort, chosen_model,
                    escalated, shadow_mode, latency_ms, outcome_ok,
                    reason, created_at_ms
             FROM route_decisions
             ORDER BY id DESC
             LIMIT ?1",
        )?;

        let rows = stmt.query_map(params![limit as i64], |r| {
            Ok(DecisionRecord {
                id: Some(r.get(0)?),
                session_id: r.get(1)?,
                provider: r.get(2)?,
                turn_kind: r.get(3)?,
                prompt_hash: r.get(4)?,
                laya_tier: r.get(5)?,
                laya_confidence: r.get(6)?,
                abstained: r.get::<_, i32>(7)? != 0,
                chosen_provider: r.get(8)?,
                chosen_tier: r.get(9)?,
                chosen_effort: r.get(10)?,
                chosen_model: r.get(11)?,
                escalated: r.get::<_, i32>(12)? != 0,
                shadow_mode: r.get::<_, i32>(13)? != 0,
                latency_ms: r.get(14)?,
                outcome_ok: r.get::<_, Option<i32>>(15)?.map(|v| v != 0),
                reason: r.get(16)?,
                created_at_ms: r.get(17)?,
            })
        })?;

        let mut out = Vec::new();
        for item in rows {
            out.push(item?);
        }
        Ok(out)
    }

    /// Return all routing decisions created at or after `since_ms`.
    pub fn decisions_since(&self, since_ms: i64) -> Result<Vec<DecisionRecord>, StoreError> {
        let conn = self.conn.lock().map_err(|_| StoreError::Poisoned)?;
        let mut stmt = conn.prepare(
            "SELECT id, session_id, provider, turn_kind, prompt_hash,
                    laya_tier, laya_confidence, abstained,
                    chosen_provider, chosen_tier, chosen_effort, chosen_model,
                    escalated, shadow_mode, latency_ms, outcome_ok,
                    reason, created_at_ms
             FROM route_decisions
             WHERE created_at_ms >= ?1
             ORDER BY id ASC",
        )?;

        let rows = stmt.query_map(params![since_ms], |r| {
            Ok(DecisionRecord {
                id: Some(r.get(0)?),
                session_id: r.get(1)?,
                provider: r.get(2)?,
                turn_kind: r.get(3)?,
                prompt_hash: r.get(4)?,
                laya_tier: r.get(5)?,
                laya_confidence: r.get(6)?,
                abstained: r.get::<_, i32>(7)? != 0,
                chosen_provider: r.get(8)?,
                chosen_tier: r.get(9)?,
                chosen_effort: r.get(10)?,
                chosen_model: r.get(11)?,
                escalated: r.get::<_, i32>(12)? != 0,
                shadow_mode: r.get::<_, i32>(13)? != 0,
                latency_ms: r.get(14)?,
                outcome_ok: r.get::<_, Option<i32>>(15)?.map(|v| v != 0),
                reason: r.get(16)?,
                created_at_ms: r.get(17)?,
            })
        })?;

        let mut out = Vec::new();
        for item in rows {
            out.push(item?);
        }
        Ok(out)
    }
}

fn parse_tier(s: &str) -> Result<Tier, StoreError> {
    match s {
        "fast" => Ok(Tier::Fast),
        "balanced" => Ok(Tier::Balanced),
        "deep" => Ok(Tier::Deep),
        other => Err(StoreError::InvalidValue(format!("tier: {other}"))),
    }
}

fn parse_effort(s: &str) -> Result<Effort, StoreError> {
    match s {
        "low" => Ok(Effort::Low),
        "medium" => Ok(Effort::Medium),
        "high" => Ok(Effort::High),
        other => Err(StoreError::InvalidValue(format!("effort: {other}"))),
    }
}
