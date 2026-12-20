use rusqlite::Connection;

use crate::store::StoreError;

/// Initialize tables, pragmas, and incremental schema migrations.
pub fn init_schema(conn: &Connection) -> Result<(), StoreError> {
    conn.execute_batch(
        "
        PRAGMA journal_mode = WAL;
        PRAGMA foreign_keys = ON;

        CREATE TABLE IF NOT EXISTS sessions (
            session_id TEXT PRIMARY KEY,
            provider TEXT NOT NULL,
            sticky_tier TEXT NOT NULL,
            sticky_effort TEXT NOT NULL,
            pinned_by_user TEXT,
            updated_at_ms INTEGER NOT NULL
        );

        CREATE TABLE IF NOT EXISTS route_decisions (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            session_id TEXT NOT NULL,
            provider TEXT NOT NULL,
            turn_kind TEXT NOT NULL,
            prompt_hash TEXT NOT NULL,
            laya_tier TEXT,
            laya_confidence REAL,
            abstained INTEGER NOT NULL,
            chosen_provider TEXT NOT NULL DEFAULT '',
            chosen_tier TEXT NOT NULL,
            chosen_effort TEXT NOT NULL,
            chosen_model TEXT NOT NULL,
            escalated INTEGER NOT NULL,
            shadow_mode INTEGER NOT NULL,
            latency_ms INTEGER NOT NULL,
            outcome_ok INTEGER,
            reason TEXT NOT NULL,
            created_at_ms INTEGER NOT NULL
        );

        CREATE INDEX IF NOT EXISTS idx_route_decisions_session
            ON route_decisions(session_id, created_at_ms);
        ",
    )?;
    ensure_column(conn, "sessions", "pinned_by_user", "TEXT")?;
    ensure_column(
        conn,
        "route_decisions",
        "chosen_provider",
        "TEXT NOT NULL DEFAULT ''",
    )?;
    conn.execute_batch("PRAGMA user_version = 2;")?;
    Ok(())
}

fn ensure_column(
    conn: &Connection,
    table: &str,
    column: &str,
    column_def: &str,
) -> Result<(), StoreError> {
    let mut stmt = conn.prepare(&format!("PRAGMA table_info({table});"))?;
    let cols = stmt
        .query_map([], |r| r.get::<_, String>(1))?
        .collect::<Result<Vec<_>, _>>()?;
    if !cols.iter().any(|c| c == column) {
        conn.execute(
            &format!("ALTER TABLE {table} ADD COLUMN {column} {column_def};"),
            [],
        )?;
    }
    Ok(())
}
