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

#[derive(Debug, Clone, PartialEq)]
pub struct OpenCodeLocalData {
    pub limits: Option<OpenCodeLimits>,
    pub today: OpenCodeUsageStats,
    pub week: OpenCodeUsageStats,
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

    balances.push(Balance {
        label: "balance.openCodeTokensToday".to_string(),
        amount: data.today.total_tokens() as f64,
        currency: "tokens".to_string(),
    });
    balances.push(Balance {
        label: "balance.openCodeTokens7d".to_string(),
        amount: data.week.total_tokens() as f64,
        currency: "tokens".to_string(),
    });
    balances.push(Balance {
        label: "balance.openCodeCost7d".to_string(),
        amount: data.week.cost_usd,
        currency: "USD".to_string(),
    });

    ProviderSnapshot {
        provider: ProviderId::OpenCode,
        account_id: account_id.to_string(),
        account_label,
        auth_method: Some("local".to_string()),
        plan,
        windows,
        balances,
        status: SnapshotStatus::Ok,
        fetched_at_unix: now,
        stale: false,
        detail: if data.limits.is_none() {
            Some("detail.openCodeStatsOnly".to_string())
        } else {
            None
        },
        detail_value: None,
    }
}
