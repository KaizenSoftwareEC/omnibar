//! App self-update check/download (GitHub Releases).
//!
//! Unauthenticated GET against the public latest-release endpoint:
//! no credentials are read or sent here. The installer asset downloaded
//! must match the release size and (when GitHub publishes it) the
//! asset SHA256 digest before it is ever launched.

use serde_json::Value;
use std::path::{Path, PathBuf};

/// Latest-release endpoint for the public OmniBar repository.
pub const LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/KaizenSoftwareEC/omnibar/releases/latest";
/// Installer asset every release must ship (same file winget/Store use).
pub const INSTALLER_ASSET_NAME: &str = "OmniBar-Setup.exe";

/// A newer release than the running app, with everything needed to
/// download + verify + launch its installer.
#[derive(Debug, Clone, PartialEq)]
pub struct UpdateInfo {
    /// Normalized latest version, no `v` prefix (e.g. `1.2.0`).
    pub version: String,
    /// Release tag as published (e.g. `v1.2.0`).
    pub tag: String,
    /// Human release page (fallback link for the UI).
    pub html_url: String,
    /// Direct installer asset URL.
    pub asset_url: String,
    pub asset_name: String,
    pub asset_size: u64,
    /// Lowercase hex SHA256 from the release asset digest, when published.
    pub asset_sha256: Option<String>,
}

/// Full latest-release state: the published version plus the update
/// payload when it is newer than the running app.
#[derive(Debug, Clone, PartialEq)]
pub struct LatestReleaseState {
    /// Normalized published version, no `v` prefix.
    pub version: String,
    pub update: Option<UpdateInfo>,
}

/// Fetch the latest release; `Ok(None)` = already up to date (or no
/// newer parseable version published).
pub async fn fetch_latest_update(current_version: &str) -> Result<Option<UpdateInfo>, String> {
    Ok(fetch_latest_release_state(current_version).await?.update)
}

/// Fetch the latest release keeping its published version even when
/// the running app is already up to date.
pub async fn fetch_latest_release_state(
    current_version: &str,
) -> Result<LatestReleaseState, String> {
    let client = super::shared_http_client();
    let resp = client
        .get(LATEST_RELEASE_URL)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .send()
        .await
        .map_err(|_| "network error".to_string())?;
    if !resp.status().is_success() {
        return Err("network error".to_string());
    }
    let body: Value = resp.json().await.map_err(|_| "bad response".to_string())?;
    parse_latest_release_state(&body, current_version)
}

/// Parse a GitHub latest-release JSON body into an update for
/// `current_version`; pure so it is unit-testable without network.
#[allow(dead_code)] // kept as the test-facing convenience wrapper
pub fn parse_latest_release(
    body: &Value,
    current_version: &str,
) -> Result<Option<UpdateInfo>, String> {
    Ok(parse_latest_release_state(body, current_version)?.update)
}

/// Parse a latest-release body keeping the published version even when
/// it is not newer (so the UI can show what was found). A newer
/// release must carry a usable installer asset: https URL, a positive
/// size (always verified), and a digest in `sha256:<64 hex>` form when
/// one is published — anything else fails closed.
pub fn parse_latest_release_state(
    body: &Value,
    current_version: &str,
) -> Result<LatestReleaseState, String> {
    let tag = body
        .get("tag_name")
        .and_then(Value::as_str)
        .ok_or_else(|| "bad response".to_string())?;
    if core::updates::parse_version(tag).is_none() {
        return Err("bad response".to_string());
    }
    let version = core::updates::normalize_version_tag(tag).to_string();
    if !core::updates::is_newer_version(tag, current_version) {
        return Ok(LatestReleaseState {
            version,
            update: None,
        });
    }
    let assets = body
        .get("assets")
        .and_then(Value::as_array)
        .ok_or_else(|| "bad response".to_string())?;
    let asset = assets
        .iter()
        .find(|a| a.get("name").and_then(Value::as_str) == Some(INSTALLER_ASSET_NAME))
        .ok_or_else(|| "update asset not available".to_string())?;
    let asset_url = asset
        .get("browser_download_url")
        .and_then(Value::as_str)
        .ok_or_else(|| "bad response".to_string())?;
    if !asset_url.starts_with("https://") {
        return Err("bad response".to_string());
    }
    let asset_size = asset
        .get("size")
        .and_then(Value::as_u64)
        .filter(|s| *s > 0)
        .ok_or_else(|| "update asset not available".to_string())?;
    let asset_sha256 = match asset.get("digest").and_then(Value::as_str) {
        None => None,
        Some(d) => {
            let hex = d
                .strip_prefix("sha256:")
                .ok_or_else(|| "bad response".to_string())?
                .trim();
            if hex.len() != 64 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
                return Err("bad response".to_string());
            }
            Some(hex.to_ascii_lowercase())
        }
    };
    Ok(LatestReleaseState {
        version: version.clone(),
        update: Some(UpdateInfo {
            version,
            tag: tag.to_string(),
            html_url: body
                .get("html_url")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
            asset_url: asset_url.to_string(),
            asset_name: INSTALLER_ASSET_NAME.to_string(),
            asset_size,
            asset_sha256,
        }),
    })
}

/// Verify a finished download against the expected size/digest.
/// Fails closed when neither expectation is present: a download with
/// nothing to check against must never be treated as verified.
pub fn verify_download(
    written: u64,
    computed_sha256_hex: &str,
    expected_size: u64,
    expected_sha256: Option<&str>,
) -> Result<(), String> {
    if expected_size == 0 && expected_sha256.is_none() {
        return Err("download verification failed".to_string());
    }
    if expected_size > 0 && written != expected_size {
        return Err("download size mismatch".to_string());
    }
    if let Some(expected) = expected_sha256 {
        if !expected.eq_ignore_ascii_case(computed_sha256_hex) {
            return Err("download verification failed".to_string());
        }
    }
    Ok(())
}

/// Download the installer asset into `dir`, verifying it before
/// returning the final path. Partial/mismatched files are removed.
pub async fn download_update_installer(info: &UpdateInfo, dir: &Path) -> Result<PathBuf, String> {
    use sha2::{Digest, Sha256};
    use tokio::io::AsyncWriteExt;

    tokio::fs::create_dir_all(dir)
        .await
        .map_err(|_| "download failed".to_string())?;
    let final_path = dir.join(format!("OmniBar-Setup-{}.exe", info.version));
    let part_path = dir.join(format!("OmniBar-Setup-{}.exe.part", info.version));
    let result = async {
        // Bounded total timeout (not the shared client's 15 s cap): a
        // stalled or endless response must fail — and clean up — rather
        // than hang the download (and its shell guard) forever.
        let client = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(30))
            .timeout(std::time::Duration::from_secs(600))
            .user_agent(format!("OmniBar/{}", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|_| "download failed".to_string())?;
        let mut resp = client
            .get(&info.asset_url)
            .send()
            .await
            .map_err(|_| "network error".to_string())?;
        if !resp.status().is_success() {
            return Err("network error".to_string());
        }
        let mut file = tokio::fs::File::create(&part_path)
            .await
            .map_err(|_| "download failed".to_string())?;
        let mut hasher = Sha256::new();
        let mut written: u64 = 0;
        loop {
            let chunk = resp
                .chunk()
                .await
                .map_err(|_| "network error".to_string())?;
            let Some(chunk) = chunk else { break };
            // Abort as soon as the stream exceeds the published size:
            // never write (or hash) bytes past the expected installer.
            if info.asset_size > 0 && written + chunk.len() as u64 > info.asset_size {
                return Err("download size mismatch".to_string());
            }
            hasher.update(&chunk);
            written += chunk.len() as u64;
            file.write_all(&chunk)
                .await
                .map_err(|_| "download failed".to_string())?;
        }
        file.flush()
            .await
            .map_err(|_| "download failed".to_string())?;
        let computed: String = hasher
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        verify_download(
            written,
            &computed,
            info.asset_size,
            info.asset_sha256.as_deref(),
        )?;
        if final_path.exists() {
            tokio::fs::remove_file(&final_path)
                .await
                .map_err(|_| "download failed".to_string())?;
        }
        tokio::fs::rename(&part_path, &final_path)
            .await
            .map_err(|_| "download failed".to_string())?;
        Ok::<PathBuf, String>(final_path.clone())
    }
    .await;
    if result.is_err() {
        let _ = tokio::fs::remove_file(&part_path).await;
    }
    result
}

/// Launch a downloaded installer with its normal visible flow.
pub fn launch_installer(path: &Path) -> Result<(), String> {
    std::process::Command::new(path)
        .spawn()
        .map(|_| ())
        .map_err(|_| "launch failed".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn release_json(tag: &str, with_asset: bool) -> Value {
        let asset = if with_asset {
            json!([{
                "name": "OmniBar-Setup.exe",
                "browser_download_url": "https://example.invalid/dl/OmniBar-Setup.exe",
                "size": 12345,
                "digest": "sha256:ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789ABCDEF0123456789"
            }])
        } else {
            json!([])
        };
        json!({
            "tag_name": tag,
            "html_url": "https://example.invalid/releases/tag/v9.9.9",
            "assets": asset,
        })
    }

    #[test]
    fn newer_release_with_asset_parses() {
        let info = parse_latest_release(&release_json("v1.2.0", true), "1.1.0")
            .unwrap()
            .unwrap();
        assert_eq!(info.version, "1.2.0");
        assert_eq!(info.tag, "v1.2.0");
        assert_eq!(info.asset_size, 12345);
        assert_eq!(
            info.asset_sha256.as_deref(),
            Some("abcdef0123456789abcdef0123456789abcdef0123456789abcdef0123456789")
        );
    }

    #[test]
    fn same_or_older_release_is_no_update() {
        assert!(parse_latest_release(&release_json("v1.1.0", true), "1.1.0")
            .unwrap()
            .is_none());
        assert!(parse_latest_release(&release_json("v1.0.0", true), "1.1.0")
            .unwrap()
            .is_none());
    }

    #[test]
    fn missing_installer_asset_is_an_error() {
        assert!(parse_latest_release(&release_json("v9.9.9", false), "1.0.0").is_err());
    }

    #[test]
    fn unparseable_tag_is_an_error() {
        assert!(parse_latest_release(&release_json("nightly", true), "1.0.0").is_err());
    }

    #[test]
    fn download_verification_checks_size_then_digest() {
        assert!(verify_download(100, "aa", 100, Some("aa")).is_ok());
        assert!(verify_download(99, "aa", 100, Some("aa")).is_err());
        assert!(verify_download(100, "bb", 100, Some("aa")).is_err());
        // No expectations at all: fail closed, never launch unverified.
        assert!(verify_download(100, "bb", 0, None).is_err());
    }

    #[test]
    fn asset_without_size_or_digest_is_rejected() {
        let body = json!({"tag_name":"v9.0.0","assets":[{"name":"OmniBar-Setup.exe","browser_download_url":"https://example.invalid/x.exe"}]});
        assert!(parse_latest_release(&body, "1.0.0").is_err());
    }

    #[test]
    fn non_https_asset_url_is_rejected() {
        let body = json!({"tag_name":"v9.0.0","assets":[{"name":"OmniBar-Setup.exe","browser_download_url":"http://example.invalid/x.exe","size":3,"digest":"sha256:aa"}]});
        assert!(parse_latest_release(&body, "1.0.0").is_err());
    }

    #[test]
    fn malformed_digest_is_rejected() {
        let body = json!({"tag_name":"v9.0.0","assets":[{"name":"OmniBar-Setup.exe","browser_download_url":"https://example.invalid/x.exe","size":3,"digest":"md5:aa"}]});
        assert!(parse_latest_release(&body, "1.0.0").is_err());
    }

    #[test]
    fn state_keeps_published_version_when_up_to_date() {
        let state = parse_latest_release_state(&release_json("v1.0.0", true), "1.2.0").unwrap();
        assert_eq!(state.version, "1.0.0");
        assert!(state.update.is_none());
    }
}
