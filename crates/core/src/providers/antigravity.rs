use super::{base, get_f64, get_str, parse_instant, window, ParseError};
use crate::{ProviderId, ProviderSnapshot};
use serde_json::Value;

// ---------------------------------------------------------------------------
// Antigravity — POST https://daily-cloudcode-pa.googleapis.com/v1internal:retrieveUserQuotaSummary
// NOTE: the unprefixed cloudcode-pa host returns dummy fractions; daily- is required.
// ---------------------------------------------------------------------------

pub fn parse_antigravity_quota(
    v: &Value,
    plan_hint: Option<&str>,
    now: i64,
) -> Result<ProviderSnapshot, ParseError> {
    let mut snap = base(ProviderId::Antigravity, now);
    snap.plan = plan_hint.map(str::to_string);
    let groups = v
        .get("groups")
        .and_then(|g| g.as_array())
        .ok_or_else(|| ParseError("antigravity quota: missing groups".into()))?;

    for group in groups {
        let group_name = get_str(group, &["displayName", "id", "name"]).unwrap_or("");
        let Some(buckets) = group.get("buckets").and_then(|b| b.as_array()) else {
            continue;
        };
        for bucket in buckets {
            if bucket
                .get("disabled")
                .and_then(|x| x.as_bool())
                .unwrap_or(false)
            {
                continue;
            }
            // remainingFraction direct, or remaining{case,value} oneof shape.
            let remaining = get_f64(bucket, &["remainingFraction", "remaining_fraction"])
                .or_else(|| bucket.get("remaining").and_then(|r| get_f64(r, &["value"])));
            let Some(remaining) = remaining else { continue };
            let bucket_id = get_str(bucket, &["bucketId", "id"]).unwrap_or("bucket");
            // Model-group labels: the API reuses one displayName ("Weekly
            // Limit Remaining") for both the Gemini and the Claude/GPT
            // weekly buckets, so derive a localized key from group + kind
            // instead of surfacing the raw English bucket name.
            let bucket_lower = bucket_id.to_ascii_lowercase();
            let group_lower = group_name.to_ascii_lowercase();
            let kind = if bucket_lower.contains("week") || bucket_lower.contains("7d") {
                Some("Weekly")
            } else if bucket_lower.contains("session") || bucket_lower.contains("5h") {
                Some("FiveHour")
            } else {
                None
            };
            let label = match (
                group_lower.contains("gemini"),
                group_lower.contains("claude") || group_lower.contains("gpt"),
                kind,
            ) {
                (true, _, Some("Weekly")) => "window.geminiWeekly".to_string(),
                (true, _, Some("FiveHour")) => "window.geminiFiveHour".to_string(),
                (_, true, Some("Weekly")) => "window.claudeWeekly".to_string(),
                (_, true, Some("FiveHour")) => "window.claudeFiveHour".to_string(),
                _ => get_str(bucket, &["displayName", "label"])
                    .map(str::to_string)
                    .unwrap_or_else(|| match kind {
                        Some("Weekly") => "window.7d".to_string(),
                        Some("FiveHour") => "window.5h".to_string(),
                        _ => {
                            if group_name.is_empty() {
                                bucket_id.to_string()
                            } else {
                                format!("{group_name} · {bucket_id}")
                            }
                        }
                    }),
            };
            let reset = bucket
                .get("resetTime")
                .or_else(|| bucket.get("reset_time"))
                .and_then(parse_instant);
            let id = if group_name.is_empty() {
                bucket_id.to_string()
            } else {
                format!("{group_name}:{bucket_id}")
            };
            let window_seconds = match kind {
                Some("Weekly") => Some(7 * 86_400),
                Some("FiveHour") => Some(5 * 3_600),
                _ => None,
            };
            snap.windows.push(window(
                &id,
                &label,
                (1.0 - remaining) * 100.0,
                reset,
                window_seconds,
            ));
        }
    }
    if snap.windows.is_empty() {
        return Err(ParseError("antigravity quota: no buckets".into()));
    }
    Ok(snap)
}

#[cfg(test)]
mod tests {
    use super::super::rfc3339_to_unix;

    #[test]
    fn rfc3339_epoch_matches_known_value() {
        // 2023-11-14T22:13:20Z == 1_700_000_000
        assert_eq!(rfc3339_to_unix("2023-11-14T22:13:20Z"), Some(1_700_000_000));
    }

    #[test]
    fn rfc3339_with_offset() {
        // 2023-11-15T00:13:20+02:00 == same instant as 22:13:20Z previous day.
        assert_eq!(
            rfc3339_to_unix("2023-11-15T00:13:20+02:00"),
            Some(1_700_000_000)
        );
    }
}
