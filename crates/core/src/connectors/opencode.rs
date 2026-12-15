//! Pure parsers and snapshot builder for OpenCode's LOCAL usage surface
//! (Windows + WSL), with no credential export or third-party API calls.
//!
//! Verified against OpenCode v2.5.1 `/openapi.json`:
//! - `opencode api GET /api/experimental/usage/limits` returns OpenCode Go
//!   meters (`rolling` = 5h, `weekly` = 7d, `monthly` = 30d) and Console
//!   budgets when signed in to an OpenCode Console workspace, or
//!   `{"location": ..., "data": null}` when signed out.
//! - `opencode stats --json --days N` returns local token/cost usage from
//!   `opencode.db` without requiring any sign-in.
//!
//! OpenCode does NOT store third-party provider (Kimi/Claude/Codex) quota
//! percentages locally, so this module never fabricates quota bars from
//! token counts.

use crate::{Balance, ProviderId, ProviderSnapshot, QuotaWindow, SnapshotStatus};
use serde::Deserialize;

/// Where an OpenCode installation was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenCodeEnvironment {
    Windows,
    Wsl(String),
}

impl OpenCodeEnvironment {
    /// Stable settings key (`windows` or `wsl:<distro>`).
    pub fn id(&self) -> String {
        match self {
            Self::Windows => "windows".to_string(),
            Self::Wsl(distro) => format!("wsl:{distro}"),
        }
    }

    /// User-facing environment suffix (proper noun / distro name).
    pub fn display_label(&self) -> String {
        match self {
            Self::Windows => "Windows".to_string(),
            Self::Wsl(distro) => format!("WSL · {distro}"),
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        if id == "windows" {
            return Some(Self::Windows);
        }
        if let Some(distro) = id.strip_prefix("wsl:") {
            let distro = distro.trim();
            if !distro.is_empty() {
                return Some(Self::Wsl(distro.to_string()));
            }
        }
        None
    }
}

/// Decode `wsl.exe -l -q` / `wsl.exe -l --running -q` output (UTF-16LE on
/// Windows, with or without BOM). Empty lines and Docker Desktop's internal
/// utility distros are skipped.
pub fn parse_wsl_distro_list(bytes: &[u8]) -> Vec<String> {
    let body = bytes.strip_prefix(&[0xFF, 0xFE]).unwrap_or(bytes);
    let units: Vec<u16> = body
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .collect();
    let text = String::from_utf16_lossy(&units);
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        let name = line.trim_matches(|c: char| c == '\0' || c.is_whitespace());
        if name.is_empty()
            || name.eq_ignore_ascii_case("docker-desktop")
            || name.eq_ignore_ascii_case("docker-desktop-data")
        {
            continue;
        }
        if !out.iter().any(|existing| existing == name) {
            out.push(name.to_string());
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
pub struct OpenCodeMeter {
    pub used_percent: f64,
    pub limited: bool,
    pub resets_at_unix: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OpenCodeGoLimits {
    pub rolling: OpenCodeMeter,
    pub weekly: OpenCodeMeter,
    pub monthly: OpenCodeMeter,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OpenCodeBudget {
    pub id: String,
    pub limit_usd: f64,
    pub spent_usd: f64,
    pub resets_at_unix: Option<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OpenCodeLimits {
    pub workspace_name: Option<String>,
    pub go: Option<OpenCodeGoLimits>,
    pub budgets: Vec<OpenCodeBudget>,
}

#[derive(Deserialize)]
struct WireLimitsResponse {
    data: Option<WireLimitsInfo>,
}

#[derive(Deserialize)]
struct WireLimitsInfo {
    workspace: Option<WireWorkspace>,
    go: Option<WireGo>,
    #[serde(default)]
    budgets: Vec<WireBudget>,
}

#[derive(Deserialize)]
struct WireWorkspace {
    name: Option<String>,
}

#[derive(Deserialize)]
struct WireGo {
    rolling: WireMeter,
    weekly: WireMeter,
    monthly: WireMeter,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireMeter {
    percent: f64,
    #[serde(default)]
    limited: bool,
    resets_at: Option<f64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireBudget {
    id: String,
    limit: f64,
    spent: f64,
    resets_at: Option<f64>,
}

fn ms_to_unix(ms: Option<f64>) -> Option<i64> {
    ms.filter(|v| v.is_finite() && *v > 0.0)
        .map(|v| (v / 1000.0).floor() as i64)
}

impl WireMeter {
    fn into_meter(self) -> OpenCodeMeter {
        let pct = if self.percent.is_finite() {
            self.percent.clamp(0.0, 100.0)
        } else {
            0.0
        };
        OpenCodeMeter {
            // A limited meter is currently blocking usage even if the
            // workspace reports a raw percentage below 100.
            used_percent: if self.limited { 100.0 } else { pct },
            limited: self.limited,
            resets_at_unix: ms_to_unix(self.resets_at),
        }
    }
}

/// Parse `GET /api/experimental/usage/limits`. `Ok(None)` means the location
/// is not signed in to an OpenCode Console workspace.
pub fn parse_usage_limits(json: &str) -> Result<Option<OpenCodeLimits>, String> {
    let raw: serde_json::Value =
        serde_json::from_str(json).map_err(|_| "invalid opencode usage limits".to_string())?;
    if !raw.is_object() || raw.get("data").is_none() {
        return Err("invalid opencode usage limits".to_string());
    }
    let resp: WireLimitsResponse =
        serde_json::from_value(raw).map_err(|_| "invalid opencode usage limits".to_string())?;
    Ok(resp.data.map(|info| OpenCodeLimits {
        workspace_name: info
            .workspace
            .and_then(|w| w.name)
            .filter(|n| !n.trim().is_empty()),
        go: info.go.map(|g| OpenCodeGoLimits {
            rolling: g.rolling.into_meter(),
            weekly: g.weekly.into_meter(),
            monthly: g.monthly.into_meter(),
        }),
        budgets: info
            .budgets
            .into_iter()
            .filter(|b| b.limit.is_finite() && b.spent.is_finite())
            .map(|b| OpenCodeBudget {
                id: b.id,
                limit_usd: b.limit.max(0.0),
                spent_usd: b.spent.max(0.0),
                resets_at_unix: ms_to_unix(b.resets_at),
            })
            .collect(),
    }))
}

#[derive(Debug, Clone, PartialEq)]
pub struct OpenCodeModelUsage {
    pub provider_id: String,
    pub model_id: String,
    pub variant: Option<String>,
    pub steps: u64,
    pub total_tokens: u64,
    pub cost_usd: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OpenCodeUsageStats {
    pub sessions: u64,
    pub prompts: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub reasoning_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
    pub cost_usd: f64,
    pub models: Vec<OpenCodeModelUsage>,
}

impl OpenCodeUsageStats {
    pub fn total_tokens(&self) -> u64 {
        self.input_tokens
            .saturating_add(self.output_tokens)
            .saturating_add(self.reasoning_tokens)
            .saturating_add(self.cache_read_tokens)
            .saturating_add(self.cache_write_tokens)
    }

    /// Aggregate tokens and cost for OpenCode's own provider lane ONLY
    /// (`providerID == "opencode"`), excluding all third-party providers.
    pub fn opencode_lane(&self) -> OpenCodeLaneUsage {
        self.models
            .iter()
            .filter(|m| m.provider_id == "opencode")
            .fold(OpenCodeLaneUsage::default(), |acc, m| OpenCodeLaneUsage {
                total_tokens: acc.total_tokens.saturating_add(m.total_tokens),
                cost_usd: acc.cost_usd + m.cost_usd,
            })
    }

    /// Aggregate consumption on OpenCode's free model lane (`providerID ==
    /// "opencode"` with a `-free` / stealth free id, or zero-cost usage).
    /// This is local consumption ONLY: OpenCode enforces the free daily
    /// request cap server-side and does not expose remaining quota.
    pub fn free_lane(&self) -> OpenCodeFreeLaneUsage {
        self.models
            .iter()
            .filter(|m| {
                m.provider_id == "opencode"
                    && (m.model_id.ends_with("-free")
                        || m.model_id == "big-pickle"
                        || m.cost_usd == 0.0)
            })
            .fold(OpenCodeFreeLaneUsage::default(), |acc, m| {
                OpenCodeFreeLaneUsage {
                    steps: acc.steps.saturating_add(m.steps),
                    total_tokens: acc.total_tokens.saturating_add(m.total_tokens),
                }
            })
    }
}

/// Per-model share of observed OpenCode-lane tokens over 7 days (variants
/// of the same model merged; third-party providers excluded).
#[derive(Debug, Clone, PartialEq)]
pub struct OpenCodeModelShare {
    pub model_id: String,
    pub total_tokens: u64,
    pub cost_usd: f64,
    /// Share of observed OpenCode tokens (0..=100) — consumption share,
    /// NOT remaining quota.
    pub share_percent: f64,
}

/// Aggregate 7-day per-model token shares for `providerID == "opencode"`,
/// sorted by token count descending.
pub fn opencode_model_shares(week: &OpenCodeUsageStats) -> Vec<OpenCodeModelShare> {
    let mut by_model: std::collections::BTreeMap<String, (u64, f64)> =
        std::collections::BTreeMap::new();
    for m in week.models.iter().filter(|m| m.provider_id == "opencode") {
        let entry = by_model.entry(m.model_id.clone()).or_insert((0, 0.0));
        entry.0 = entry.0.saturating_add(m.total_tokens);
        entry.1 += m.cost_usd;
    }
    let total: u64 = by_model.values().map(|(t, _)| *t).sum();
    let mut shares: Vec<OpenCodeModelShare> = by_model
        .into_iter()
        .map(|(model_id, (total_tokens, cost_usd))| OpenCodeModelShare {
            model_id,
            total_tokens,
            cost_usd,
            share_percent: if total > 0 {
                (total_tokens as f64 / total as f64) * 100.0
            } else {
                0.0
            },
        })
        .collect();
    shares.sort_by(|a, b| {
        b.total_tokens
            .cmp(&a.total_tokens)
            .then_with(|| a.model_id.cmp(&b.model_id))
    });
    shares
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct OpenCodeLaneUsage {
    pub total_tokens: u64,
    pub cost_usd: f64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OpenCodeFreeLaneUsage {
    pub steps: u64,
    pub total_tokens: u64,
}

/// Read-only query counting user prompts (`?1` = min `time_created` ms)
/// whose FIRST assistant reply in the same session used `opencode`.
/// Returns an integer only — never reads prompt or message text.
pub const FREE_PROMPTS_SQL: &str = "\
SELECT COUNT(*)
FROM session_message u
WHERE u.type = 'user'
  AND u.time_created >= ?1
  AND (
    SELECT CASE WHEN json_valid(a.data)
      THEN json_extract(a.data, '$.model.providerID') END
    FROM session_message a
    WHERE a.session_id = u.session_id
      AND a.type = 'assistant'
      AND a.time_created >= u.time_created
    ORDER BY a.time_created ASC
    LIMIT 1
  ) = 'opencode'";

/// Read-only query for the latest free-lane HTTP 429 (`?1` = min
/// `time_created` ms). Returns `(time_created_ms, retry_after_ms)` only.
pub const LATEST_FREE_LIMIT_SQL: &str = "\
SELECT m.time_created,
       CASE WHEN json_valid(m.data)
         THEN json_extract(m.data, '$.error.retryAfterMs') END
FROM session_message m
WHERE m.type IN ('assistant', 'idle')
  AND m.time_created >= ?1
  AND CASE WHEN json_valid(m.data) THEN json_extract(m.data, '$.error.status') END = 429
  AND (
    CASE WHEN json_valid(m.data)
      THEN json_extract(m.data, '$.error.type') END LIKE '%free-limit%'
    OR CASE WHEN json_valid(m.data)
      THEN json_extract(m.data, '$.error.response.body') END LIKE '%FreeUsageLimitError%'
    OR CASE WHEN json_valid(m.data)
      THEN json_extract(m.data, '$.model.providerID') END = 'opencode'
  )
ORDER BY m.time_created DESC
LIMIT 1";

/// One bucket of observed OpenCode-lane token consumption.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenCodeUsagePoint {
    pub bucket_start_unix: i64,
    pub tokens: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct OpenCodePeriodTokens {
    pub free_tokens: u64,
    pub lane_tokens: u64,
    pub lane_cost: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OpenCodeUsageSeries {
    pub hourly_24h: Vec<OpenCodeUsagePoint>,
    pub daily_7d: Vec<OpenCodeUsagePoint>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct OpenCodeTokenAggregates {
    pub today: OpenCodePeriodTokens,
    pub week: OpenCodePeriodTokens,
    pub hourly_24h: Vec<OpenCodeUsagePoint>,
    pub daily_7d: Vec<OpenCodeUsagePoint>,
    pub model_shares: Vec<OpenCodeModelShare>,
}

impl OpenCodeTokenAggregates {
    pub fn series(&self) -> OpenCodeUsageSeries {
        OpenCodeUsageSeries {
            hourly_24h: self.hourly_24h.clone(),
            daily_7d: self.daily_7d.clone(),
        }
    }

    /// Build `OpenCodeUsageStats` for snapshot construction. For the week
    /// period, per-model rows are preserved so `free_lane()` and
    /// `opencode_lane()` keep working unchanged.
    pub fn period_stats(&self, week: bool) -> OpenCodeUsageStats {
        let p = if week { &self.week } else { &self.today };
        let models = if week {
            self.model_shares
                .iter()
                .map(|s| OpenCodeModelUsage {
                    provider_id: "opencode".to_string(),
                    model_id: s.model_id.clone(),
                    variant: None,
                    steps: 0,
                    total_tokens: s.total_tokens,
                    cost_usd: s.cost_usd,
                })
                .collect()
        } else {
            // Today only needs aggregate tokens; represent free vs paid split
            // with two synthetic opencode entries when they differ.
            let mut v = Vec::new();
            if p.free_tokens > 0 {
                v.push(OpenCodeModelUsage {
                    provider_id: "opencode".to_string(),
                    model_id: "opencode-free".to_string(),
                    variant: None,
                    steps: 0,
                    total_tokens: p.free_tokens,
                    cost_usd: 0.0,
                });
            }
            if p.lane_tokens > p.free_tokens {
                v.push(OpenCodeModelUsage {
                    provider_id: "opencode".to_string(),
                    model_id: "opencode-paid".to_string(),
                    variant: None,
                    steps: 0,
                    total_tokens: p.lane_tokens - p.free_tokens,
                    cost_usd: p.lane_cost,
                });
            }
            v
        };
        OpenCodeUsageStats {
            sessions: 0,
            prompts: 0,
            input_tokens: p.lane_tokens,
            output_tokens: 0,
            reasoning_tokens: 0,
            cache_read_tokens: 0,
            cache_write_tokens: 0,
            cost_usd: p.lane_cost,
            models,
        }
    }
}

/// Read-only grouped aggregation over `session_message` assistant rows for
/// `providerID == "opencode"` (`?1` = min `time_created` ms). Returns compact
/// `(hour_ms, day_ms, model_id, is_free, tokens, cost)` rows.
pub const BUCKETED_STATS_SQL: &str = "\
SELECT
  (m.time_created / 3600000) * 3600000,
  CASE WHEN json_valid(m.data) THEN json_extract(m.data, '$.model.id') END,
  CASE WHEN json_extract(m.data, '$.model.id') LIKE '%-free'
         OR json_extract(m.data, '$.model.id') = 'big-pickle'
         OR COALESCE(json_extract(m.data, '$.cost'), 0) = 0
       THEN 1 ELSE 0 END,
  SUM(COALESCE(json_extract(m.data, '$.tokens.input'), 0)
    + COALESCE(json_extract(m.data, '$.tokens.output'), 0)
    + COALESCE(json_extract(m.data, '$.tokens.reasoning'), 0)
    + COALESCE(json_extract(m.data, '$.tokens.cache.read'), 0)
    + COALESCE(json_extract(m.data, '$.tokens.cache.write'), 0)),
  SUM(COALESCE(json_extract(m.data, '$.cost'), 0.0))
FROM session_message m
WHERE m.type = 'assistant'
  AND m.time_created >= ?1
  AND CASE WHEN json_valid(m.data) THEN 1 ELSE 0 END = 1
  AND CASE WHEN json_valid(m.data) THEN json_extract(m.data, '$.model.providerID') END = 'opencode'
  AND CASE WHEN json_valid(m.data) THEN json_extract(m.data, '$.tokens') END IS NOT NULL
GROUP BY 1, 2, 3";

/// Build zero-filled 24h (hourly) and 7d (local Windows midnight) grids plus
/// today/week token & cost totals from `BUCKETED_STATS_SQL` rows.
pub fn build_token_aggregates(
    rows: &[(i64, String, bool, u64, f64)],
    now_unix: i64,
    utc_offset_secs: i32,
) -> OpenCodeTokenAggregates {
    let hour_start = now_unix - now_unix.rem_euclid(3_600);
    let day_start = crate::history::local_day_start_unix(now_unix, utc_offset_secs);
    let mut hourly_24h: Vec<OpenCodeUsagePoint> = (0..24)
        .map(|i| OpenCodeUsagePoint {
            bucket_start_unix: hour_start - (23 - i) * 3_600,
            tokens: 0,
        })
        .collect();
    let mut daily_7d: Vec<OpenCodeUsagePoint> = (0..7)
        .map(|i| OpenCodeUsagePoint {
            bucket_start_unix: day_start - (6 - i) * 86_400,
            tokens: 0,
        })
        .collect();
    let mut today = OpenCodePeriodTokens::default();
    let mut week = OpenCodePeriodTokens::default();
    let mut by_model: std::collections::BTreeMap<String, (u64, f64)> =
        std::collections::BTreeMap::new();
    let today_start_ms = day_start * 1000;

    for (hour_ms, model, is_free, tokens, cost) in rows {
        let entry = by_model.entry(model.clone()).or_insert((0, 0.0));
        entry.0 = entry.0.saturating_add(*tokens);
        entry.1 += *cost;
        week.lane_tokens = week.lane_tokens.saturating_add(*tokens);
        week.lane_cost += *cost;
        if *is_free {
            week.free_tokens = week.free_tokens.saturating_add(*tokens);
        }
        if *hour_ms >= today_start_ms {
            today.lane_tokens = today.lane_tokens.saturating_add(*tokens);
            today.lane_cost += *cost;
            if *is_free {
                today.free_tokens = today.free_tokens.saturating_add(*tokens);
            }
        }
        let hour_unix = hour_ms / 1000;
        if let Some(slot) = hourly_24h
            .iter_mut()
            .find(|p| p.bucket_start_unix == hour_unix)
        {
            slot.tokens = slot.tokens.saturating_add(*tokens);
        }
        let row_day_start = crate::history::local_day_start_unix(hour_unix, utc_offset_secs);
        if let Some(slot) = daily_7d
            .iter_mut()
            .find(|p| p.bucket_start_unix == row_day_start)
        {
            slot.tokens = slot.tokens.saturating_add(*tokens);
        }
    }
    let total_lane = week.lane_tokens;
    let mut model_shares: Vec<OpenCodeModelShare> = by_model
        .into_iter()
        .map(|(model_id, (total_tokens, cost_usd))| OpenCodeModelShare {
            model_id,
            total_tokens,
            cost_usd,
            share_percent: if total_lane > 0 {
                (total_tokens as f64 / total_lane as f64) * 100.0
            } else {
                0.0
            },
        })
        .collect();
    model_shares.sort_by(|a, b| {
        b.total_tokens
            .cmp(&a.total_tokens)
            .then_with(|| a.model_id.cmp(&b.model_id))
    });
    OpenCodeTokenAggregates {
        today,
        week,
        hourly_24h,
        daily_7d,
        model_shares,
    }
}

/// Fixed read-only Python probe executed inside a WSL distro when SQLite
/// over `\\wsl.localhost` (9P) cannot open OpenCode's WAL database from
/// Windows. Reuses the exact same SQL constants; `sys.argv` carries only
/// `(db_path, day_start_ms, week_start_ms, now_ms)` (all validated integers
/// / allowlisted path). Prints counts + 429 timestamps as JSON — never text.
pub fn wsl_db_probe_py() -> &'static str {
    static SCRIPT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SCRIPT.get_or_init(|| {
        format!(
            "import sqlite3, sys, json\n\
             db_path, day_start, week_start = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])\n\
             conn = sqlite3.connect('file:' + db_path + '?mode=ro', uri=True, timeout=1.5)\n\
             conn.execute('PRAGMA query_only = ON')\n\
             FREE_SQL = r\"\"\"{FREE_PROMPTS_SQL}\"\"\"\n\
             LIMIT_SQL = r\"\"\"{LATEST_FREE_LIMIT_SQL}\"\"\"\n\
             pt = conn.execute(FREE_SQL, (day_start,)).fetchone()[0]\n\
             pw = conn.execute(FREE_SQL, (week_start,)).fetchone()[0]\n\
             row = conn.execute(LIMIT_SQL, (week_start,)).fetchone()\n\
             print(json.dumps({{'prompts_today': max(0, pt), 'prompts_week': max(0, pw), \
             'error_created_ms': row[0] if row else None, \
             'retry_after_ms': row[1] if row else None}}))\n"
        )
    })
}

/// Single-round-trip read-only probe returning prompts, latest 429 and all
/// bucketed OpenCode token rows (for 24h/7d charts, model shares and totals).
pub fn wsl_snapshot_probe_py() -> &'static str {
    static SCRIPT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    SCRIPT.get_or_init(|| {
        format!(
            "import sqlite3, sys, json\n\
             db_path, day_start, week_start = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])\n\
             conn = sqlite3.connect('file:' + db_path + '?mode=ro', uri=True, timeout=1.5)\n\
             conn.execute('PRAGMA query_only = ON')\n\
             FREE_SQL = r\"\"\"{FREE_PROMPTS_SQL}\"\"\"\n\
             LIMIT_SQL = r\"\"\"{LATEST_FREE_LIMIT_SQL}\"\"\"\n\
             BUCKET_SQL = r\"\"\"{BUCKETED_STATS_SQL}\"\"\"\n\
             pt = conn.execute(FREE_SQL, (day_start,)).fetchone()[0]\n\
             pw = conn.execute(FREE_SQL, (week_start,)).fetchone()[0]\n\
             row = conn.execute(LIMIT_SQL, (week_start,)).fetchone()\n\
             buckets = conn.execute(BUCKET_SQL, (week_start,)).fetchall()\n\
             print(json.dumps({{'prompts_today': max(0, pt), 'prompts_week': max(0, pw), \
             'error_created_ms': row[0] if row else None, \
             'retry_after_ms': row[1] if row else None, 'buckets': buckets}}))\n"
        )
    })
}

#[derive(Debug, Clone, PartialEq)]
pub struct WslSnapshotProbe {
    pub aggregates: OpenCodeTokenAggregates,
    pub prompts_today: u64,
    pub prompts_week: u64,
    pub free_limit: Option<OpenCodeFreeLimit>,
}

#[derive(Deserialize)]
struct WireSnapshotProbe {
    prompts_today: i64,
    prompts_week: i64,
    error_created_ms: Option<i64>,
    retry_after_ms: Option<i64>,
    buckets: Vec<(i64, String, i64, u64, f64)>,
}

pub fn parse_wsl_snapshot_probe_json(
    json: &str,
    now_unix: i64,
    utc_offset_secs: i32,
) -> Result<WslSnapshotProbe, String> {
    let wire: WireSnapshotProbe =
        serde_json::from_str(json.trim()).map_err(|_| "invalid wsl snapshot probe".to_string())?;
    let rows: Vec<(i64, String, bool, u64, f64)> = wire
        .buckets
        .into_iter()
        .map(|(h, m, free, tok, cost)| (h, m, free != 0, tok, cost))
        .collect();
    Ok(WslSnapshotProbe {
        aggregates: build_token_aggregates(&rows, now_unix, utc_offset_secs),
        prompts_today: wire.prompts_today.max(0) as u64,
        prompts_week: wire.prompts_week.max(0) as u64,
        free_limit: wire
            .error_created_ms
            .map(|created| free_limit_from_db_row(created, wire.retry_after_ms)),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WslDbProbeOutput {
    pub prompts_today: u64,
    pub prompts_week: u64,
    pub free_limit: Option<OpenCodeFreeLimit>,
}

#[derive(Deserialize)]
struct WireDbProbe {
    prompts_today: i64,
    prompts_week: i64,
    error_created_ms: Option<i64>,
    retry_after_ms: Option<i64>,
}

/// Parse the JSON printed by `WSL_DB_PROBE_PY`. Expiry filtering is done by
/// the caller against its own clock.
pub fn parse_wsl_db_probe_json(json: &str) -> Result<WslDbProbeOutput, String> {
    let wire: WireDbProbe =
        serde_json::from_str(json.trim()).map_err(|_| "invalid wsl db probe".to_string())?;
    Ok(WslDbProbeOutput {
        prompts_today: wire.prompts_today.max(0) as u64,
        prompts_week: wire.prompts_week.max(0) as u64,
        free_limit: wire
            .error_created_ms
            .map(|created| free_limit_from_db_row(created, wire.retry_after_ms)),
    })
}

/// Convert a `(time_created_ms, retry_after_ms)` row from `LATEST_FREE_LIMIT_SQL`
/// into an `OpenCodeFreeLimit` (falling back to next 00:10 UTC if absent).
pub fn free_limit_from_db_row(
    time_created_ms: i64,
    retry_after_ms: Option<i64>,
) -> OpenCodeFreeLimit {
    let reset_ms = match retry_after_ms.filter(|ms| *ms > 0) {
        Some(ms) => time_created_ms.saturating_add(ms),
        None => fallback_free_reset_unix(time_created_ms / 1000) * 1000,
    };
    OpenCodeFreeLimit {
        resets_at_unix: reset_ms / 1000,
    }
}

#[derive(Deserialize)]
struct WireStats {
    #[serde(default)]
    sessions: u64,
    #[serde(default)]
    prompts: u64,
    #[serde(default)]
    tokens: WireTokens,
    #[serde(default)]
    cost: f64,
    #[serde(default)]
    models: Vec<WireModelUsage>,
}

#[derive(Debug, Default, Deserialize)]
struct WireTokens {
    #[serde(default)]
    input: u64,
    #[serde(default)]
    output: u64,
    #[serde(default)]
    reasoning: u64,
    #[serde(default)]
    cache: WireCacheTokens,
}

#[derive(Debug, Default, Deserialize)]
struct WireCacheTokens {
    #[serde(default)]
    read: u64,
    #[serde(default)]
    write: u64,
}

#[derive(Deserialize)]
struct WireModelUsage {
    model: WireModelId,
    #[serde(default)]
    steps: u64,
    #[serde(default)]
    tokens: WireTokens,
    #[serde(default)]
    cost: f64,
}

#[derive(Deserialize)]
struct WireModelId {
    id: String,
    #[serde(rename = "providerID")]
    provider_id: String,
    variant: Option<String>,
}

/// Parse `opencode stats --json [--days N]`. Missing counters default to 0;
/// a non-object payload fails closed.
pub fn parse_usage_stats(json: &str) -> Result<OpenCodeUsageStats, String> {
    let raw: serde_json::Value =
        serde_json::from_str(json).map_err(|_| "invalid opencode stats".to_string())?;
    if !raw.is_object() {
        return Err("invalid opencode stats".to_string());
    }
    let s: WireStats =
        serde_json::from_value(raw).map_err(|_| "invalid opencode stats".to_string())?;
    Ok(OpenCodeUsageStats {
        sessions: s.sessions,
        prompts: s.prompts,
        input_tokens: s.tokens.input,
        output_tokens: s.tokens.output,
        reasoning_tokens: s.tokens.reasoning,
        cache_read_tokens: s.tokens.cache.read,
        cache_write_tokens: s.tokens.cache.write,
        cost_usd: if s.cost.is_finite() {
            s.cost.max(0.0)
        } else {
            0.0
        },
        models: s
            .models
            .into_iter()
            .map(|m| OpenCodeModelUsage {
                provider_id: m.model.provider_id,
                model_id: m.model.id,
                variant: m.model.variant,
                steps: m.steps,
                total_tokens: m
                    .tokens
                    .input
                    .saturating_add(m.tokens.output)
                    .saturating_add(m.tokens.reasoning)
                    .saturating_add(m.tokens.cache.read)
                    .saturating_add(m.tokens.cache.write),
                cost_usd: if m.cost.is_finite() {
                    m.cost.max(0.0)
                } else {
                    0.0
                },
            })
            .collect(),
    })
}

/// Active free-lane HTTP 429 with its reset deadline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenCodeFreeLimit {
    pub resets_at_unix: i64,
}

/// Verified daily reset boundary for OpenCode's free lane (~00:10 UTC),
/// used only when a 429 arrives without `retryAfterMs`.
pub fn fallback_free_reset_unix(from_unix: i64) -> i64 {
    let day_start = from_unix - from_unix.rem_euclid(86_400);
    let candidate = day_start + 10 * 60;
    if from_unix < candidate {
        candidate
    } else {
        candidate + 86_400
    }
}

#[derive(Deserialize)]
struct WireSessionList {
    data: Vec<WireSessionSummary>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireSessionSummary {
    id: String,
    outcome: Option<String>,
    model: Option<WireSessionModel>,
    time: WireSessionTimes,
}

#[derive(Deserialize)]
struct WireSessionModel {
    #[serde(rename = "providerID")]
    provider_id: Option<String>,
}

#[derive(Deserialize)]
struct WireSessionTimes {
    updated: Option<i64>,
}

fn safe_path_segment(id: &str) -> bool {
    !id.is_empty()
        && id.chars().count() <= 128
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// Extract up to 8 recently failed `opencode`-provider session ids from
/// `GET /api/session?limit=30` (metadata only; titles are never read).
pub fn parse_failed_free_sessions(json: &str, now_ms: i64) -> Result<Vec<String>, String> {
    let raw: serde_json::Value =
        serde_json::from_str(json).map_err(|_| "invalid opencode session list".to_string())?;
    let rows: Vec<WireSessionSummary> =
        if let Ok(list) = serde_json::from_value::<WireSessionList>(raw.clone()) {
            list.data
        } else if raw.is_array() {
            serde_json::from_value(raw).map_err(|_| "invalid opencode session list".to_string())?
        } else {
            return Err("invalid opencode session list".to_string());
        };
    let cutoff = now_ms.saturating_sub(86_400_000);
    Ok(rows
        .into_iter()
        .filter(|s| {
            s.outcome.as_deref() == Some("failed")
                && s.model.as_ref().and_then(|m| m.provider_id.as_deref()) == Some("opencode")
                && s.time.updated.is_some_and(|u| u >= cutoff)
                && safe_path_segment(&s.id)
        })
        .take(8)
        .map(|s| s.id)
        .collect())
}

#[derive(Deserialize)]
struct WireMessageList {
    data: Vec<WireMessageError>,
}

#[derive(Deserialize)]
struct WireMessageError {
    #[serde(rename = "type")]
    kind: String,
    outcome: Option<String>,
    time: Option<WireMessageTime>,
    error: Option<WireStructuredError>,
}

#[derive(Deserialize)]
struct WireMessageTime {
    created: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireStructuredError {
    #[serde(rename = "type")]
    kind: Option<String>,
    status: Option<u16>,
    retry_after_ms: Option<i64>,
    response: Option<WireErrorResponse>,
}

#[derive(Deserialize)]
struct WireErrorResponse {
    body: Option<String>,
}

/// Read ONLY terminal `idle` error metadata from a session's message list
/// to detect an active OpenCode free-lane HTTP 429 and its reset deadline.
/// Message content and prompts are never deserialized.
pub fn parse_free_limit_from_messages(json: &str) -> Option<OpenCodeFreeLimit> {
    let raw: serde_json::Value = serde_json::from_str(json).ok()?;
    let rows: Vec<WireMessageError> =
        if let Ok(list) = serde_json::from_value::<WireMessageList>(raw.clone()) {
            list.data
        } else if raw.is_array() {
            serde_json::from_value(raw).ok()?
        } else {
            return None;
        };
    rows.into_iter()
        .filter_map(|m| {
            if m.kind != "idle" || m.outcome.as_deref() != Some("failed") {
                return None;
            }
            let err = m.error?;
            if err.status != Some(429) {
                return None;
            }
            let is_free_limit = err
                .kind
                .as_deref()
                .is_some_and(|k| k.contains("free-limit"))
                || err
                    .response
                    .as_ref()
                    .and_then(|r| r.body.as_deref())
                    .is_some_and(|b| b.contains("FreeUsageLimitError"));
            if !is_free_limit {
                return None;
            }
            let created_ms = m.time?.created;
            let reset_ms = match err.retry_after_ms.filter(|ms| *ms > 0) {
                Some(ms) => created_ms.saturating_add(ms),
                None => fallback_free_reset_unix(created_ms / 1000) * 1000,
            };
            Some(OpenCodeFreeLimit {
                resets_at_unix: reset_ms / 1000,
            })
        })
        .max_by_key(|l| l.resets_at_unix)
}

#[derive(Debug, Clone, PartialEq)]
pub struct OpenCodeLocalData {
    pub limits: Option<OpenCodeLimits>,
    pub today: OpenCodeUsageStats,
    pub week: OpenCodeUsageStats,
    pub free_limit: Option<OpenCodeFreeLimit>,
    /// Provider-filtered prompt counts from read-only SQLite; `None` when
    /// unavailable (never falls back to unfiltered `stats.prompts`).
    pub free_prompts_today: Option<u64>,
    pub free_prompts_week: Option<u64>,
}

/// Build a sanitized `ProviderSnapshot` from local OpenCode data only.
pub fn build_local_snapshot(
    account_id: &str,
    account_label: Option<String>,
    data: &OpenCodeLocalData,
    now: i64,
) -> ProviderSnapshot {
    let mut windows = Vec::new();
    let mut balances = Vec::new();
    let mut plan = None;

    if let Some(limits) = &data.limits {
        plan = limits.workspace_name.clone();
        if let Some(go) = &limits.go {
            for (id, label, secs, meter) in [
                ("5h", "window.5h", 5 * 3600, &go.rolling),
                ("7d", "window.7d", 7 * 86_400, &go.weekly),
                ("monthly", "window.monthly", 30 * 86_400, &go.monthly),
            ] {
                windows.push(QuotaWindow {
                    id: id.to_string(),
                    label: label.to_string(),
                    used_percent: meter.used_percent,
                    resets_at_unix: meter.resets_at_unix,
                    window_seconds: Some(secs),
                });
            }
        }
        for budget in &limits.budgets {
            if budget.limit_usd <= 0.0 {
                continue;
            }
            windows.push(QuotaWindow {
                id: format!("budget:{}", budget.id),
                label: "window.budget".to_string(),
                used_percent: (budget.spent_usd / budget.limit_usd * 100.0).clamp(0.0, 100.0),
                resets_at_unix: budget.resets_at_unix,
                window_seconds: None,
            });
            balances.push(Balance {
                label: "balance.consoleBudget".to_string(),
                amount: (budget.limit_usd - budget.spent_usd).max(0.0),
                currency: "USD".to_string(),
            });
        }
    }

    if data.limits.is_some() {
        // Signed in to Console/Go: show OpenCode's own provider lane only.
        let lane_today = data.today.opencode_lane();
        let lane_week = data.week.opencode_lane();
        balances.push(Balance {
            label: "balance.openCodeTokensToday".to_string(),
            amount: lane_today.total_tokens as f64,
            currency: "tokens".to_string(),
        });
        balances.push(Balance {
            label: "balance.openCodeTokens7d".to_string(),
            amount: lane_week.total_tokens as f64,
            currency: "tokens".to_string(),
        });
        balances.push(Balance {
            label: "balance.openCodeCost7d".to_string(),
            amount: lane_week.cost_usd,
            currency: "USD".to_string(),
        });
    } else {
        // Free lane only: never mix third-party tokens or global prompt counts.
        let free_today = data.today.free_lane();
        let free_week = data.week.free_lane();
        if free_today.total_tokens > 0 || free_week.total_tokens > 0 {
            balances.push(Balance {
                label: "balance.openCodeFreeTokensToday".to_string(),
                amount: free_today.total_tokens as f64,
                currency: "tokens".to_string(),
            });
            balances.push(Balance {
                label: "balance.openCodeFreeTokens7d".to_string(),
                amount: free_week.total_tokens as f64,
                currency: "tokens".to_string(),
            });
        }
        if let (Some(today), Some(week)) = (data.free_prompts_today, data.free_prompts_week) {
            balances.push(Balance {
                label: "balance.openCodePromptsToday".to_string(),
                amount: today as f64,
                currency: "prompts".to_string(),
            });
            balances.push(Balance {
                label: "balance.openCodePrompts7d".to_string(),
                amount: week as f64,
                currency: "prompts".to_string(),
            });
        }
    }

    let mut status = SnapshotStatus::Ok;
    let mut detail = None;
    let mut detail_value = None;
    if data.limits.is_none() {
        match data.free_limit.filter(|l| l.resets_at_unix > now) {
            Some(active) => {
                status = SnapshotStatus::RateLimited {
                    retry_after_secs: Some((active.resets_at_unix - now) as u64),
                };
                detail = Some("detail.openCodeFreeLimited".to_string());
                detail_value = Some(active.resets_at_unix);
            }
            None => {
                detail = Some("detail.openCodeFreeQuotaUnavailable".to_string());
            }
        }
    }

    ProviderSnapshot {
        provider: ProviderId::OpenCode,
        account_id: account_id.to_string(),
        account_label,
        auth_method: Some("local".to_string()),
        plan,
        windows,
        balances,
        status,
        fetched_at_unix: now,
        stale: false,
        detail,
        detail_value,
    }
}
