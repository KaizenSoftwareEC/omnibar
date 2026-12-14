//! App-version comparison for the update checker (pure, no I/O).
//!
//! Versions are the workspace `Cargo.toml` version (e.g. `1.2.3`); release
//! tags carry a `v` prefix (e.g. `v1.2.3`). Comparison is numeric per
//! dot-separated component, missing components count as 0, and a
//! `-`/`+` suffix after a component's digits (pre-release/build marker)
//! is ignored for ordering; other trailing junk rejects the version.

use std::cmp::Ordering;

/// Strip an optional leading `v`/`V` and surrounding whitespace.
pub fn normalize_version_tag(tag: &str) -> &str {
    let tag = tag.trim();
    tag.strip_prefix(['v', 'V']).unwrap_or(tag)
}

/// Parse `1.2.3-beta` into `[1, 2, 3]`; `None` when any component has no
/// leading digits.
pub fn parse_version(version: &str) -> Option<Vec<u64>> {
    let version = normalize_version_tag(version);
    if version.is_empty() {
        return None;
    }
    let mut parts = Vec::new();
    for part in version.split('.') {
        let digits: String = part.chars().take_while(|c| c.is_ascii_digit()).collect();
        if digits.is_empty() {
            return None;
        }
        // Only a pre-release/build suffix may follow the digits;
        // anything else (path separators, junk) is not a version.
        let suffix = &part[digits.len()..];
        if !suffix.is_empty() && !suffix.starts_with('-') && !suffix.starts_with('+') {
            return None;
        }
        parts.push(digits.parse::<u64>().ok()?);
    }
    Some(parts)
}

/// Numeric comparison with zero-padding (`1.2` == `1.2.0`); `None` when
/// either side fails to parse.
pub fn compare_versions(a: &str, b: &str) -> Option<Ordering> {
    let a = parse_version(a)?;
    let b = parse_version(b)?;
    let len = a.len().max(b.len());
    for i in 0..len {
        let ord = a
            .get(i)
            .copied()
            .unwrap_or(0)
            .cmp(&b.get(i).copied().unwrap_or(0));
        if ord != Ordering::Equal {
            return Some(ord);
        }
    }
    Some(Ordering::Equal)
}

/// True when `latest` parses and is strictly newer than `current`.
pub fn is_newer_version(latest: &str, current: &str) -> bool {
    compare_versions(latest, current) == Some(Ordering::Greater)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_release_tags_against_plain_versions() {
        assert!(is_newer_version("v1.2.0", "1.1.9"));
        assert!(!is_newer_version("v1.0.0", "1.0.0"));
        assert!(!is_newer_version("1.0.0", "1.0.0"));
    }

    #[test]
    fn compares_numerically_not_lexically() {
        assert!(is_newer_version("v1.10.0", "1.9.9"));
        assert!(!is_newer_version("v2.0", "10.0"));
    }

    #[test]
    fn pads_missing_components_with_zero() {
        assert_eq!(compare_versions("1.2", "1.2.0"), Some(Ordering::Equal));
        assert!(is_newer_version("1.2.1", "1.2"));
    }

    #[test]
    fn ignores_suffix_after_leading_digits() {
        assert!(is_newer_version("1.2.3-beta", "1.2.2"));
        assert_eq!(parse_version("v1.2.3-rc.1"), Some(vec![1, 2, 3, 1]));
    }

    #[test]
    fn rejects_components_without_pure_digits() {
        assert_eq!(parse_version("v2/evil"), None);
        assert_eq!(parse_version("1.2.x"), None);
        assert_eq!(parse_version("1.2.3 beta"), None);
    }

    #[test]
    fn rejects_unparseable_versions() {
        assert_eq!(compare_versions("abc", "1.0.0"), None);
        assert_eq!(compare_versions("1.0.0", ""), None);
        assert!(!is_newer_version("latest", "1.0.0"));
        assert_eq!(normalize_version_tag("  V2.0 "), "2.0");
    }
}
