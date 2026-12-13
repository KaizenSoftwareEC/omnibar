//! Pure, edge-triggered alert evaluation over provider snapshots (ROADMAP §1).
//!
//! The engine answers three questions per refresh: did a window cross below
//! its remaining threshold, did it hit zero / recover, and is a reset
//! imminent? Events fire on transitions only — never repeatedly for the same
//! state — so callers can dispatch toasts/sounds/overlays directly. All
//! side effects (tray icon, toast, sound, overlay) live in the shell; this
//! module only compares snapshots against thresholds.
//!
//! Only healthy fresh data may alert: snapshots that are not `Ok` or are
//! `stale` (last-known-good after a failed refresh) never fire and silently
//! clear their window state, so tray-critical state stays honest.

use crate::{ProviderId, ProviderSnapshot, SnapshotStatus, CRITICAL_REMAINING_PERCENT};
use std::collections::{HashMap, HashSet};

/// Default "reset is imminent" horizon: 15 minutes (ROADMAP §1, Kimi).
pub const DEFAULT_RESET_SOON_SECS: i64 = 900;

/// Coarse classification of a quota window for per-window thresholds (S3).
/// Provider window ids are not normalized (`"5h"`/`"primary"` vs `"7d"`/
/// `"secondary"`), so classification combines the id text with the reported
/// `window_seconds` when available.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WindowKind {
    /// Short rolling window (5h/session).
    Session,
    /// Weekly window.
    Weekly,
    /// Anything else (monthly, unknown buckets).
    Other,
}

pub fn classify_window(id: &str, window_seconds: Option<u64>) -> WindowKind {
    if let Some(secs) = window_seconds {
        if secs <= 6 * 3600 {
            return WindowKind::Session;
        }
        if (2 * 86_400..14 * 86_400).contains(&secs) {
            return WindowKind::Weekly;
        }
        return WindowKind::Other;
    }
    let id = id.to_ascii_lowercase();
    if id.contains("5h") || id.contains("session") || id.contains("primary") {
        WindowKind::Session
    } else if id.contains("7d") || id.contains("week") || id.contains("secondary") {
        WindowKind::Weekly
    } else {
        WindowKind::Other
    }
}

/// Per-provider threshold mode (S3): follow the global setting, pin a custom
/// remaining-percent threshold, or silence alerts for that provider.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ProviderThresholdMode {
    Global,
    Custom(f64),
    Off,
}

/// Threshold configuration the evaluator runs against. The service settings
/// layer persists the user-facing fields and builds this value; `core` never
/// touches storage.
#[derive(Debug, Clone, PartialEq)]
pub struct AlertConfig {
    /// Remaining percent below which a window breaches (default 20%).
    pub global_threshold_percent: f64,
    /// Optional override for session (5h) windows; beats provider Custom.
    pub session_threshold_percent: Option<f64>,
    /// Optional override for weekly windows; beats provider Custom.
    pub weekly_threshold_percent: Option<f64>,
    /// Per-provider modes. Providers absent here use `Global`.
    pub per_provider: HashMap<ProviderId, ProviderThresholdMode>,
    /// Reset-soon horizon in seconds (default 15 min).
    pub reset_soon_secs: i64,
}

impl Default for AlertConfig {
    fn default() -> Self {
        Self {
            global_threshold_percent: CRITICAL_REMAINING_PERCENT,
            session_threshold_percent: None,
            weekly_threshold_percent: None,
            per_provider: HashMap::new(),
            reset_soon_secs: DEFAULT_RESET_SOON_SECS,
        }
    }
}

impl AlertConfig {
    /// Effective remaining-percent threshold for one window, or `None` when
    /// alerts are off for the provider. Precedence, most specific first:
    /// provider Off > per-window-kind override > provider Custom > global.
    pub fn threshold_for(&self, provider: ProviderId, kind: WindowKind) -> Option<f64> {
        let mode = self.per_provider.get(&provider).copied();
        if matches!(mode, Some(ProviderThresholdMode::Off)) {
            return None;
        }
        let kind_override = match kind {
            WindowKind::Session => self.session_threshold_percent,
            WindowKind::Weekly => self.weekly_threshold_percent,
            WindowKind::Other => None,
        };
        if let Some(v) = kind_override {
            return Some(v);
        }
        match mode {
            Some(ProviderThresholdMode::Custom(v)) => Some(v),
            _ => Some(self.global_threshold_percent),
        }
    }
}

/// One alert transition. Shells map these to user-facing copy via locale
/// keys; payloads carry only ids and numbers, never secrets.
#[derive(Debug, Clone, PartialEq)]
pub enum AlertEvent {
    /// Remaining percent crossed below the effective threshold.
    ThresholdBreach {
        provider: ProviderId,
        account_id: String,
        window_id: String,
        remaining_percent: f64,
    },
    /// Remaining percent hit zero (session exhausted).
    Exhausted {
        provider: ProviderId,
        account_id: String,
        window_id: String,
    },
    /// A previously breached/exhausted window is healthy again.
    Restored {
        provider: ProviderId,
        account_id: String,
        window_id: String,
        remaining_percent: f64,
    },
    /// The window resets within the configured horizon.
    ResetSoon {
        provider: ProviderId,
        account_id: String,
        window_id: String,
        resets_at_unix: i64,
    },
    /// Pace projection runs dry before the window resets (predictive, §7):
    /// fires once per reset cycle while the projection stays behind.
    PaceRunningOut {
        provider: ProviderId,
        account_id: String,
        window_id: String,
        projected_exhaustion_unix: i64,
    },
    /// The stored OAuth credential expires within the warning window.
    CredentialExpiring {
        provider: ProviderId,
        account_id: String,
        expires_at_unix: i64,
    },
}

#[derive(Debug, Default, Clone)]
struct WindowAlertState {
    breached: bool,
    exhausted: bool,
    /// Reset timestamp already warned about, so each reset cycle fires once.
    reset_soon_for: Option<i64>,
}

/// Transition memory between evaluations. Held by the shell across refreshes;
/// entries for windows/providers no longer present are pruned on evaluate.
#[derive(Debug, Default, Clone)]
pub struct AlertState {
    windows: HashMap<(ProviderId, String, String), WindowAlertState>,
    /// Last expiry value already warned about, per provider.
    credentials: HashMap<(ProviderId, String), i64>,
    /// Reset timestamp (or projection day) already pace-warned about, per window.
    pace_warned: HashMap<(ProviderId, String, String), i64>,
}

impl AlertState {
    /// True while any tracked window is breached or exhausted — drives the
    /// red tray icon (S1).
    pub fn any_breached(&self) -> bool {
        self.windows.values().any(|s| s.breached || s.exhausted)
    }

    /// Compare fresh snapshots against the previous state and return the
    /// transition events. Non-`Ok` or stale snapshots never fire and clear
    /// their window state silently.
    pub fn evaluate(
        &mut self,
        snaps: &[ProviderSnapshot],
        config: &AlertConfig,
        now_unix: i64,
    ) -> Vec<AlertEvent> {
        let mut events = Vec::new();
        let mut present: HashSet<(ProviderId, String, String)> = HashSet::new();

        for snap in snaps {
            let gated = matches!(snap.status, SnapshotStatus::Ok) && !snap.stale;
            for window in &snap.windows {
                let key = (snap.provider, snap.account_id.clone(), window.id.clone());
                present.insert(key.clone());
                let st = self.windows.entry(key).or_default();
                if !gated {
                    *st = WindowAlertState::default();
                    continue;
                }

                let remaining = window.remaining_percent();
                let kind = classify_window(&window.id, window.window_seconds);
                let Some(threshold) = config.threshold_for(snap.provider, kind) else {
                    // Provider alerts Off silences every event for this
                    // window (breach, exhausted, reset-soon) and clears its
                    // tracked state, so the tray-critical flag drops too.
                    *st = WindowAlertState::default();
                    continue;
                };
                let exhausted_now = remaining <= 0.0;
                let breached_now = exhausted_now || remaining < threshold;

                if exhausted_now && !st.exhausted {
                    events.push(AlertEvent::Exhausted {
                        provider: snap.provider,
                        account_id: snap.account_id.clone(),
                        window_id: window.id.clone(),
                    });
                } else if !breached_now && (st.breached || st.exhausted) {
                    events.push(AlertEvent::Restored {
                        provider: snap.provider,
                        account_id: snap.account_id.clone(),
                        window_id: window.id.clone(),
                        remaining_percent: remaining,
                    });
                } else if breached_now && !exhausted_now && !st.breached {
                    events.push(AlertEvent::ThresholdBreach {
                        provider: snap.provider,
                        account_id: snap.account_id.clone(),
                        window_id: window.id.clone(),
                        remaining_percent: remaining,
                    });
                }
                st.breached = breached_now;
                st.exhausted = exhausted_now;

                if let Some(resets_at) = window.resets_at_unix {
                    let until = resets_at - now_unix;
                    if until > 0
                        && until <= config.reset_soon_secs
                        && st.reset_soon_for != Some(resets_at)
                    {
                        st.reset_soon_for = Some(resets_at);
                        events.push(AlertEvent::ResetSoon {
                            provider: snap.provider,
                            account_id: snap.account_id.clone(),
                            window_id: window.id.clone(),
                            resets_at_unix: resets_at,
                        });
                    }
                }
            }
        }

        self.windows.retain(|k, _| present.contains(k));
        events
    }
}

impl AlertState {
    /// Predictive pace alerts (§7): fires `PaceRunningOut` once per reset
    /// cycle when the projection runs dry before the reset. Reports that
    /// last until reset (or carry no projection) stay silent.
    pub fn evaluate_pace(&mut self, reports: &[crate::pace::PaceReport]) -> Vec<AlertEvent> {
        let mut events = Vec::new();
        let mut present: HashSet<(ProviderId, String, String)> = HashSet::new();
        for report in reports {
            let key = (
                report.provider,
                report.account_id.clone(),
                report.window_id.clone(),
            );
            present.insert(key.clone());
            // Exhausted windows already alert via the Exhausted event; the
            // pace alert must not duplicate that notification.
            if report.state == crate::pace::PaceState::Exhausted {
                continue;
            }
            let Some(projected) = report.projected_exhaustion_unix else {
                continue;
            };
            if report.lasts_until_reset != Some(false) {
                continue;
            }
            let dedup = report.resets_at_unix.unwrap_or(projected);
            if self.pace_warned.get(&key) == Some(&dedup) {
                continue;
            }
            self.pace_warned.insert(key, dedup);
            events.push(AlertEvent::PaceRunningOut {
                provider: report.provider,
                account_id: report.account_id.clone(),
                window_id: report.window_id.clone(),
                projected_exhaustion_unix: projected,
            });
        }
        self.pace_warned.retain(|k, _| present.contains(k));
        events
    }
}

/// Edge-triggered credential-expiry warning (S6): fires once per distinct
/// `expires_at_unix` value when expiry is within `warn_within_secs`. Pasted
/// API keys have no expiry (`None`) and never fire; already-expired values
/// do not fire here (the refresh pipeline handles those via re-login).
pub fn evaluate_credential(
    state: &mut AlertState,
    provider: ProviderId,
    account_id: &str,
    expires_at_unix: Option<i64>,
    now_unix: i64,
    warn_within_secs: i64,
) -> Vec<AlertEvent> {
    let key = (provider, account_id.to_string());
    let Some(exp) = expires_at_unix else {
        state.credentials.remove(&key);
        return Vec::new();
    };
    let until = exp - now_unix;
    if until > 0 && until <= warn_within_secs && state.credentials.get(&key) != Some(&exp) {
        state.credentials.insert(key, exp);
        return vec![AlertEvent::CredentialExpiring {
            provider,
            account_id: account_id.to_string(),
            expires_at_unix: exp,
        }];
    }
    Vec::new()
}
