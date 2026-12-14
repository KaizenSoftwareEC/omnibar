//! Pure parsers for OpenCode's local credential surface (Windows + WSL).
//!
//! OpenCode v2 stores credentials in SQLite and exposes them through
//! `opencode auth list --format json` (secret-free metadata) and
//! `opencode auth export <integrationID>` (JSON including secrets). Legacy
//! OpenCode v1 wrote `~/.local/share/opencode/auth.json`.
//!
//! Security invariant (SECURITY.md): OAuth refresh tokens from OpenCode are
//! never copied into OmniBar's vault — rotating a shared refresh token can
//! invalidate OpenCode's own session. The wire structs below intentionally
//! omit `refresh`, so deserialization discards it immediately.

use crate::auth::TokenSet;
use crate::ProviderId;
use serde::Deserialize;
use std::collections::BTreeMap;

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

/// Decode `wsl.exe -l -q` output (UTF-16LE on Windows, with or without BOM).
/// Empty lines and Docker Desktop's internal utility distros are skipped.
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

/// Secret-free metadata for one credential connection in OpenCode v2.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenCodeIntegrationMeta {
    pub integration_id: String,
    pub name: String,
    pub connection_id: String,
    pub label: String,
    /// `"key"`, `"oauth"`, or whatever method OpenCode reports.
    pub method: String,
}

#[derive(Deserialize)]
struct WireListedIntegration {
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    connections: Vec<WireListedConnection>,
}

#[derive(Deserialize)]
struct WireListedConnection {
    #[serde(rename = "type", default)]
    kind: String,
    id: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    method: String,
}

/// Decode a JSON array row-by-row: non-array / all-malformed payloads fail
/// closed, while a single malformed row never hides valid siblings.
fn parse_rows_tolerant<T: serde::de::DeserializeOwned>(
    json: &str,
    err_msg: &str,
) -> Result<Vec<T>, String> {
    let raw: Vec<serde_json::Value> =
        serde_json::from_str(json).map_err(|_| err_msg.to_string())?;
    let mut parsed = Vec::new();
    let mut failures = 0usize;
    for value in raw {
        match serde_json::from_value::<T>(value) {
            Ok(row) => parsed.push(row),
            Err(_) => failures += 1,
        }
    }
    if failures > 0 && parsed.is_empty() {
        return Err(err_msg.to_string());
    }
    Ok(parsed)
}

/// Parse `opencode auth list --format json` (metadata only, never secrets).
pub fn parse_auth_list(json: &str) -> Result<Vec<OpenCodeIntegrationMeta>, String> {
    let rows: Vec<WireListedIntegration> = parse_rows_tolerant(json, "invalid opencode auth list")?;
    let mut out = Vec::new();
    for row in rows {
        for conn in row.connections {
            if !conn.kind.is_empty() && conn.kind != "credential" {
                continue;
            }
            out.push(OpenCodeIntegrationMeta {
                integration_id: row.id.clone(),
                name: if row.name.is_empty() {
                    row.id.clone()
                } else {
                    row.name.clone()
                },
                label: if conn.label.is_empty() {
                    row.id.clone()
                } else {
                    conn.label
                },
                connection_id: conn.id,
                method: conn.method,
            });
        }
    }
    Ok(out)
}

/// A credential exported from OpenCode, normalized for OmniBar's vault.
/// OAuth carries access + expiry ONLY (never a shared refresh token).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenCodeSecret {
    ApiKey(String),
    OAuth {
        access: String,
        expires_ms: Option<i64>,
    },
}

impl OpenCodeSecret {
    pub fn is_oauth(&self) -> bool {
        matches!(self, Self::OAuth { .. })
    }

    /// Convert into the vault's `TokenSet` (always `refresh_token: None`).
    pub fn into_token_set(self) -> TokenSet {
        match self {
            Self::ApiKey(key) => TokenSet {
                access_token: key,
                refresh_token: None,
                expires_in_secs: None,
                expires_at_unix: None,
            },
            Self::OAuth { access, expires_ms } => TokenSet {
                access_token: access,
                refresh_token: None,
                expires_in_secs: None,
                expires_at_unix: expires_ms.filter(|ms| *ms > 0).map(|ms| ms / 1000),
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenCodeExportedCredential {
    pub connection_id: String,
    pub integration_id: String,
    pub label: String,
    pub active: bool,
    pub secret: OpenCodeSecret,
}

#[derive(Deserialize)]
struct WireExport {
    id: String,
    #[serde(rename = "integrationID")]
    integration_id: String,
    #[serde(default)]
    label: String,
    #[serde(default)]
    active: bool,
    value: WireSecretValue,
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum WireSecretValue {
    // v2 `auth export` tags API keys as `"key"`; v1 / migration used `"api"`.
    #[serde(rename = "key", alias = "api")]
    Api { key: String },
    Oauth {
        access: String,
        expires: Option<i64>,
    },
    #[serde(other)]
    Other,
}

impl WireSecretValue {
    fn into_secret(self) -> Option<OpenCodeSecret> {
        match self {
            Self::Api { key } if !key.trim().is_empty() => Some(OpenCodeSecret::ApiKey(key)),
            Self::Oauth { access, expires } if !access.trim().is_empty() => {
                Some(OpenCodeSecret::OAuth {
                    access,
                    expires_ms: expires,
                })
            }
            _ => None,
        }
    }
}

/// Parse `opencode auth export <integrationID>` output. Unknown entry types
/// (e.g. `wellknown`) are skipped without failing the whole export.
pub fn parse_auth_export(json: &str) -> Result<Vec<OpenCodeExportedCredential>, String> {
    let rows: Vec<WireExport> = parse_rows_tolerant(json, "invalid opencode auth export")?;
    Ok(rows
        .into_iter()
        .filter_map(|row| {
            let secret = row.value.into_secret()?;
            Some(OpenCodeExportedCredential {
                connection_id: row.id,
                label: if row.label.is_empty() {
                    row.integration_id.clone()
                } else {
                    row.label
                },
                integration_id: row.integration_id,
                active: row.active,
                secret,
            })
        })
        .collect())
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
enum LegacyEntry {
    Api {
        key: String,
    },
    Oauth {
        access: String,
        expires: Option<i64>,
    },
    #[serde(other)]
    Other,
}

/// Read-only fallback for OpenCode v1 `~/.local/share/opencode/auth.json`.
pub fn parse_legacy_auth_json(json: &str) -> Vec<OpenCodeExportedCredential> {
    let map: BTreeMap<String, LegacyEntry> = match serde_json::from_str(json) {
        Ok(map) => map,
        Err(_) => return Vec::new(),
    };
    map.into_iter()
        .filter_map(|(id, entry)| {
            let secret = match entry {
                LegacyEntry::Api { key } if !key.trim().is_empty() => OpenCodeSecret::ApiKey(key),
                LegacyEntry::Oauth { access, expires } if !access.trim().is_empty() => {
                    OpenCodeSecret::OAuth {
                        access,
                        expires_ms: expires,
                    }
                }
                _ => return None,
            };
            Some(OpenCodeExportedCredential {
                connection_id: format!("legacy-{id}"),
                label: id.clone(),
                integration_id: id,
                active: true,
                secret,
            })
        })
        .collect()
}

/// Map an OpenCode integration id to the OmniBar remote provider whose
/// quota endpoint and parser can read it. Returns `None` for integrations
/// OmniBar cannot meter (custom endpoints, Copilot, Meta, plain Gemini keys).
pub fn upstream_for(integration_id: &str, is_oauth: bool) -> Option<ProviderId> {
    match integration_id.trim().to_ascii_lowercase().as_str() {
        "anthropic" | "claude" | "claude-code" => Some(ProviderId::Claude),
        "openai" | "openai-codex" => Some(ProviderId::Codex),
        "kimi" | "kimi-code" | "kimi-code-plan" | "kimi-code-plan-global" => Some(ProviderId::Kimi),
        "google" | "antigravity" if is_oauth => Some(ProviderId::Antigravity),
        _ => None,
    }
}

/// OpenCode's Kimi plan ids encode the account region (`global` = `.ai`).
/// Returns `None` when the generic Kimi ids defer to the user's setting.
pub fn kimi_international_for(integration_id: &str) -> Option<bool> {
    match integration_id.trim().to_ascii_lowercase().as_str() {
        "kimi-code-plan-global" => Some(true),
        "kimi-code-plan" => Some(false),
        _ => None,
    }
}
