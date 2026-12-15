//! Strictly read-only SQLite access to OpenCode's local `opencode.db`.
//!
//! Privacy & safety contract:
//! - Opened with `SQLITE_OPEN_READ_ONLY | SQLITE_OPEN_NO_MUTEX` (no `CREATE`,
//!   no `READ_WRITE`, no `URI`) plus `PRAGMA query_only = ON`.
//! - Executes only the two integer/timestamp queries in `core::connectors::opencode`
//!   (`FREE_PROMPTS_SQL`, `LATEST_FREE_LIMIT_SQL`). Prompt text, message
//!   content, titles and credentials never leave the database.

use core::connectors::opencode::{
    build_token_aggregates, free_limit_from_db_row, OpenCodeFreeLimit, WslSnapshotProbe,
    BUCKETED_STATS_SQL, FREE_PROMPTS_SQL, LATEST_FREE_LIMIT_SQL,
};
use rusqlite::{Connection, OpenFlags};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenCodeDbStats {
    pub prompts_today: u64,
    pub prompts_week: u64,
    pub free_limit: Option<OpenCodeFreeLimit>,
}

/// Read provider-filtered prompt counts (today / last 7 days) and any active
/// free-lane 429 from `opencode.db`. Returns `None` if the file is missing,
/// locked past the busy timeout, or not an OpenCode v2 database.
pub fn read_opencode_db(db_path: &Path, now_ms: i64) -> Option<OpenCodeDbStats> {
    let run = || -> rusqlite::Result<OpenCodeDbStats> {
        let conn = Connection::open_with_flags(
            db_path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        conn.pragma_update(None, "query_only", true)?;
        conn.busy_timeout(Duration::from_millis(1500))?;

        let day_start_ms = crate::local_day_start_ms(now_ms / 1000);
        let week_start_ms = now_ms.saturating_sub(7 * 86_400_000);

        let prompts_today = conn
            .query_row(FREE_PROMPTS_SQL, [day_start_ms], |r| r.get::<_, i64>(0))?
            .max(0) as u64;
        let prompts_week = conn
            .query_row(FREE_PROMPTS_SQL, [week_start_ms], |r| r.get::<_, i64>(0))?
            .max(0) as u64;
        let free_limit = conn
            .query_row(LATEST_FREE_LIMIT_SQL, [week_start_ms], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, Option<i64>>(1)?))
            })
            .map(|(created_ms, retry_ms)| free_limit_from_db_row(created_ms, retry_ms))
            .ok()
            .filter(|l| l.resets_at_unix.saturating_mul(1000) > now_ms);

        Ok(OpenCodeDbStats {
            prompts_today,
            prompts_week,
            free_limit,
        })
    };
    run().ok()
}

/// Single-connection read-only snapshot: prompts, latest 429 and bucketed
/// OpenCode token rows for 24h/7d charts, model shares and period totals.
pub fn read_opencode_snapshot_db(db_path: &Path, now_ms: i64) -> Option<WslSnapshotProbe> {
    let run = || -> rusqlite::Result<WslSnapshotProbe> {
        let conn = Connection::open_with_flags(
            db_path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )?;
        conn.pragma_update(None, "query_only", true)?;
        conn.busy_timeout(Duration::from_millis(1500))?;

        let day_start_ms = crate::local_day_start_ms(now_ms / 1000);
        let week_start_ms = now_ms.saturating_sub(7 * 86_400_000);

        let prompts_today = conn
            .query_row(FREE_PROMPTS_SQL, [day_start_ms], |r| r.get::<_, i64>(0))?
            .max(0) as u64;
        let prompts_week = conn
            .query_row(FREE_PROMPTS_SQL, [week_start_ms], |r| r.get::<_, i64>(0))?
            .max(0) as u64;
        let free_limit = conn
            .query_row(LATEST_FREE_LIMIT_SQL, [week_start_ms], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, Option<i64>>(1)?))
            })
            .map(|(created_ms, retry_ms)| free_limit_from_db_row(created_ms, retry_ms))
            .ok()
            .filter(|l| l.resets_at_unix.saturating_mul(1000) > now_ms);

        let mut stmt = conn.prepare(BUCKETED_STATS_SQL)?;
        let rows: Vec<(i64, String, bool, u64, f64)> = stmt
            .query_map([week_start_ms], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, Option<String>>(1)?.unwrap_or_default(),
                    r.get::<_, i64>(2)? != 0,
                    r.get::<_, i64>(3)?.max(0) as u64,
                    r.get::<_, f64>(4)?,
                ))
            })?
            .filter_map(|r| r.ok())
            .collect();

        Ok(WslSnapshotProbe {
            aggregates: build_token_aggregates(
                &rows,
                now_ms / 1000,
                crate::local_utc_offset_secs(now_ms / 1000),
            ),
            prompts_today,
            prompts_week,
            free_limit,
        })
    };
    run().ok()
}

/// Locate `opencode.db` for a host (Windows) OpenCode installation.
pub fn host_opencode_db() -> Option<PathBuf> {
    if let Some(custom) = std::env::var_os("OPENCODE_DB").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(custom));
    }
    if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(xdg).join("opencode").join("opencode.db"));
    }
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    Some(
        PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("opencode")
            .join("opencode.db"),
    )
}

/// Map an absolute Linux path inside a WSL distro to its `\\wsl.localhost`
/// UNC path so the Windows host can open it read-only. Rejects relative
/// paths and `..` traversal.
pub fn wsl_opencode_db_unc(distro: &str, linux_path: &str) -> Option<PathBuf> {
    if distro.is_empty()
        || distro.contains(['\\', '/', ':'])
        || !linux_path.starts_with('/')
        || linux_path.contains('\0')
    {
        return None;
    }
    let mut unc = format!(r"\\wsl.localhost\{distro}");
    for seg in linux_path.split('/').filter(|s| !s.is_empty()) {
        if seg == "." || seg == ".." {
            return None;
        }
        unc.push('\\');
        unc.push_str(seg);
    }
    Some(PathBuf::from(unc))
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    #[test]
    fn wsl_unc_path_maps_home_and_rejects_traversal() {
        assert_eq!(
            wsl_opencode_db_unc("Ubuntu", "/home/hitsu/.local/share/opencode/opencode.db"),
            Some(PathBuf::from(
                r"\\wsl.localhost\Ubuntu\home\hitsu\.local\share\opencode\opencode.db"
            ))
        );
        assert_eq!(wsl_opencode_db_unc("Ubuntu", "relative/opencode.db"), None);
        assert_eq!(
            wsl_opencode_db_unc("Ubuntu", "/home/hitsu/../../etc/passwd"),
            None
        );
        assert_eq!(wsl_opencode_db_unc("Ubuntu", ""), None);
    }

    #[test]
    fn read_only_db_filters_prompts_and_429_without_modifying_file() {
        let dir = std::env::temp_dir().join(format!("omnibar-db-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("opencode.db");
        let _ = std::fs::remove_file(&path);

        let now_ms = 1_797_300_000_000i64; // 2026-12-14T21:20:00Z
        let day_start = now_ms - now_ms.rem_euclid(86_400_000);
        {
            let conn = Connection::open(&path).unwrap();
            conn.execute_batch(
                "CREATE TABLE session_message (
                    id TEXT PRIMARY KEY, session_id TEXT, type TEXT,
                    time_created INTEGER, data TEXT
                );",
            )
            .unwrap();
            let insert = |id: &str, sess: &str, kind: &str, t: i64, data: &str| {
                conn.execute(
                    "INSERT INTO session_message (id, session_id, type, time_created, data) VALUES (?1, ?2, ?3, ?4, ?5)",
                    rusqlite::params![id, sess, kind, t, data],
                )
                .unwrap();
            };
            // Today, OpenCode free prompt.
            insert(
                "u1",
                "s1",
                "user",
                day_start + 1000,
                r#"{"type":"user","text":"hola"}"#,
            );
            insert(
                "a1",
                "s1",
                "assistant",
                day_start + 1010,
                r#"{"model":{"id":"muse-ember-1.1-free","providerID":"opencode"}}"#,
            );
            // Today, third-party Kimi prompt (must NOT be counted).
            insert(
                "u2",
                "s2",
                "user",
                day_start + 2000,
                r#"{"type":"user","text":"kimi"}"#,
            );
            insert(
                "a2",
                "s2",
                "assistant",
                day_start + 2010,
                r#"{"model":{"id":"kimi-for-coding","providerID":"kimi-code-plan-global"}}"#,
            );
            // Today, OpenCode prompt with a retry (counted ONCE).
            insert("u3", "s3", "user", day_start + 3000, r#"{"type":"user"}"#);
            insert(
                "a3a",
                "s3",
                "assistant",
                day_start + 3010,
                r#"{"model":{"id":"flint-v1.1-free","providerID":"opencode"}}"#,
            );
            insert(
                "a3b",
                "s3",
                "assistant",
                day_start + 3020,
                r#"{"model":{"id":"flint-v1.1-free","providerID":"opencode"}}"#,
            );
            // Yesterday, OpenCode prompt (7d only) + active free-limit 429 at reset = day_start + 5000 + 60000.
            insert("u4", "s4", "user", day_start - 1000, r#"{"type":"user"}"#);
            insert(
                "a4",
                "s4",
                "assistant",
                day_start - 900,
                r#"{"model":{"id":"deepseek-v4.1-flash-free","providerID":"opencode"}}"#,
            );
            insert(
                "a4f",
                "s4",
                "assistant",
                now_ms - 30_000,
                r#"{"model":{"id":"deepseek-v4.1-flash-free","providerID":"opencode"},"error":{"status":429,"type":"provider.free-limit","retryAfterMs":600000,"response":{"body":"{\"error\":{\"type\":\"FreeUsageLimitError\"}}"}}}"#,
            );
        }

        let hash_before = Sha256::digest(std::fs::read(&path).unwrap());
        let stats = read_opencode_db(&path, now_ms).expect("read-only stats");
        let hash_after = Sha256::digest(std::fs::read(&path).unwrap());

        assert_eq!(
            stats.prompts_today, 2,
            "only today's opencode prompts (u1, u3)"
        );
        assert_eq!(stats.prompts_week, 3, "7d opencode prompts (u4, u1, u3)");
        assert_eq!(
            stats.free_limit.map(|l| l.resets_at_unix),
            Some((now_ms + 570_000) / 1000)
        );
        assert_eq!(
            hash_before, hash_after,
            "database file must stay byte-identical"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
