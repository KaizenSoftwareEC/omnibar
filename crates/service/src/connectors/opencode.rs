//! On-demand OpenCode discovery and import across the host (Windows) and
//! WSL distros (S1, S3, S4).
//!
//! Security boundaries:
//! - Runs ONLY when the user explicitly clicks detect/import in Settings.
//! - The UI sends identifiers (`environment`, `integration_id`,
//!   `connection_id`); `service` re-reads the secret from OpenCode itself so
//!   secret bytes never cross the UI boundary, even in-process.
//! - Subprocess stdout is never logged (exports contain secrets).
//! - Imported OAuth credentials keep access + expiry ONLY (no refresh token).

use crate::http::{account_slot_available, store_tokens_for};
use crate::pipeline::compute_snapshots_fresh;
use crate::settings::{
    current_settings, local_account_key, settings_update, LocalAccountSource, SettingsPatch,
    MAX_ACCOUNTS_PER_PROVIDER, MAX_ACCOUNT_LABEL_CHARS,
};
use crate::state::{has_stored_credential, AppState};
use core::connectors::opencode::{
    parse_auth_export, parse_auth_list, parse_legacy_auth_json, parse_wsl_distro_list,
    upstream_for, OpenCodeEnvironment, OpenCodeExportedCredential,
};
use core::ProviderId;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const COMMAND_TIMEOUT: Duration = Duration::from_secs(12);
const MAX_STDOUT_BYTES: u64 = 4 * 1024 * 1024;
const MAX_INTEGRATION_ID_CHARS: usize = 128;

/// Secret-free discovery row shown in the Settings import preview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OpenCodeDiscoveredAccount {
    pub environment: String,
    pub environment_label: String,
    pub integration_id: String,
    pub integration_name: String,
    pub connection_id: String,
    pub label: String,
    /// `"key"` or `"oauth"`.
    pub auth_method: String,
    /// Vault id of the remote provider (`kimi`, `claude`, ...), or `None`
    /// when OmniBar cannot meter this integration.
    pub upstream: Option<String>,
    pub active: bool,
}

/// User's import selection. Identifiers only — never secret bytes.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct OpenCodeImportRequest {
    pub environment: String,
    pub integration_id: String,
    pub connection_id: String,
}

fn valid_integration_id(id: &str) -> bool {
    !id.is_empty()
        && !id.starts_with('-')
        && id.chars().count() <= MAX_INTEGRATION_ID_CHARS
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

fn format_account_label(integration_label: &str, env: &OpenCodeEnvironment) -> String {
    format!("{} · {}", integration_label.trim(), env.display_label())
        .chars()
        .take(MAX_ACCOUNT_LABEL_CHARS)
        .collect()
}

fn new_local_account_id(existing: &HashSet<String>) -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    loop {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let digest = Sha256::digest(format!("{}:{nanos}:{n}", std::process::id()).as_bytes());
        let hex: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
        let id = format!("acc-{hex}");
        if !existing.contains(&id) {
            return id;
        }
    }
}

fn dedupe_discovered(rows: Vec<OpenCodeDiscoveredAccount>) -> Vec<OpenCodeDiscoveredAccount> {
    let mut seen = HashSet::new();
    rows.into_iter()
        .filter(|r| {
            seen.insert((
                r.environment.clone(),
                r.integration_id.clone(),
                r.connection_id.clone(),
            ))
        })
        .collect()
}

/// One exported credential paired with its integration display name.
#[derive(Debug, Clone)]
struct NamedCredential {
    integration_name: String,
    cred: OpenCodeExportedCredential,
}

fn discovered_from_named(
    env: &OpenCodeEnvironment,
    rows: Vec<NamedCredential>,
) -> Vec<OpenCodeDiscoveredAccount> {
    rows.into_iter()
        .map(|row| {
            let c = row.cred;
            let is_oauth = c.secret.is_oauth();
            let upstream =
                upstream_for(&c.integration_id, is_oauth).map(|p| p.vault_id().to_string());
            OpenCodeDiscoveredAccount {
                environment: env.id(),
                environment_label: env.display_label(),
                integration_id: c.integration_id,
                integration_name: row.integration_name,
                connection_id: c.connection_id,
                label: c.label,
                auth_method: if is_oauth { "oauth" } else { "key" }.to_string(),
                upstream,
                active: c.active,
            }
        })
        .collect()
}

fn legacy_named(creds: Vec<OpenCodeExportedCredential>) -> Vec<NamedCredential> {
    creds
        .into_iter()
        .map(|cred| NamedCredential {
            integration_name: cred.integration_id.clone(),
            cred,
        })
        .collect()
}

/// Run a child process on a blocking thread with a hard timeout, no console
/// window on Windows, null stdin/stderr and a bounded stdout buffer.
async fn run_command(program: PathBuf, args: Vec<String>) -> Result<Vec<u8>, String> {
    run_command_with_timeout(program, args, COMMAND_TIMEOUT).await
}

async fn run_command_with_timeout(
    program: PathBuf,
    args: Vec<String>,
    timeout: Duration,
) -> Result<Vec<u8>, String> {
    tokio::task::spawn_blocking(move || {
        let mut cmd = Command::new(program);
        cmd.args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        let mut child = cmd.spawn().map_err(|_| "spawn failed".to_string())?;
        let mut stdout = child.stdout.take().ok_or("missing stdout")?;
        let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            let mut limited = std::io::Read::take(&mut stdout, MAX_STDOUT_BYTES);
            let _ = std::io::Read::read_to_end(&mut limited, &mut buf);
            let _ = tx.send(buf);
        });
        let deadline = std::time::Instant::now() + timeout;
        let status = loop {
            match child.try_wait() {
                Ok(Some(st)) => break st,
                Ok(None) => {
                    if std::time::Instant::now() >= deadline {
                        let _ = child.kill();
                        let _ = child.wait();
                        return Err("command timed out".to_string());
                    }
                    std::thread::sleep(Duration::from_millis(25));
                }
                Err(_) => return Err("wait failed".to_string()),
            }
        };
        if !status.success() {
            return Err(format!("exit {}", status.code().unwrap_or(-1)));
        }
        // A wrapper or background helper may inherit stdout and outlive the
        // direct child; bound the pipe drain so inherited handles never hang
        // discovery or import on an unbounded `join()`.
        rx.recv_timeout(Duration::from_secs(1))
            .map_err(|_| "stdout drain timed out".to_string())
    })
    .await
    .map_err(|_| "join failed".to_string())?
}

fn find_on_path(exe: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    let candidates: &[&str] = if cfg!(windows) {
        &["exe", "cmd", "bat"]
    } else {
        &[""]
    };
    for dir in std::env::split_paths(&path_var) {
        for ext in candidates {
            let name = if ext.is_empty() {
                exe.to_string()
            } else {
                format!("{exe}.{ext}")
            };
            let p = dir.join(name);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

fn host_opencode_bin() -> Option<PathBuf> {
    if let Some(p) = find_on_path("opencode") {
        return Some(p);
    }
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    let bin = if cfg!(windows) {
        "opencode.exe"
    } else {
        "opencode"
    };
    let p = PathBuf::from(home).join(".opencode").join("bin").join(bin);
    p.is_file().then_some(p)
}

fn legacy_auth_path() -> Option<PathBuf> {
    if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(xdg).join("opencode").join("auth.json"));
    }
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    Some(
        PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("opencode")
            .join("auth.json"),
    )
}

fn read_legacy_host() -> Vec<OpenCodeExportedCredential> {
    let Some(path) = legacy_auth_path() else {
        return Vec::new();
    };
    std::fs::read_to_string(path)
        .map(|text| parse_legacy_auth_json(&text))
        .unwrap_or_default()
}

/// Invocation strategy inside a WSL distro. The official OpenCode installer
/// adds `~/.opencode/bin` to `~/.bashrc` only, which non-interactive `sh`
/// and `wsl.exe` default PATHs do not read — hence the explicit `HomeBin`
/// fallback before `LoginShell`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WslMode {
    Direct,
    HomeBin,
    LoginShell,
}

impl WslMode {
    const ALL: [Self; 3] = [Self::Direct, Self::HomeBin, Self::LoginShell];
}

/// How to invoke OpenCode inside one target environment.
#[derive(Debug, Clone)]
enum OpencodeRunner {
    Host(PathBuf),
    Wsl { distro: String, mode: WslMode },
}

impl OpencodeRunner {
    async fn run(&self, args: &[&str]) -> Result<Vec<u8>, String> {
        match self {
            Self::Host(bin) => {
                run_command(bin.clone(), args.iter().map(|s| (*s).to_string()).collect()).await
            }
            Self::Wsl { distro, mode } => {
                let mut argv = vec!["-d".to_string(), distro.clone(), "--".to_string()];
                match mode {
                    WslMode::Direct => {
                        argv.push("opencode".to_string());
                        argv.extend(args.iter().map(|s| (*s).to_string()));
                    }
                    WslMode::HomeBin | WslMode::LoginShell => {
                        // Fixed script; arguments arrive as positional params
                        // (`"$@"`) so no id is ever interpolated into shell text.
                        let script = match mode {
                            WslMode::HomeBin => "exec \"$HOME/.opencode/bin/opencode\" \"$@\"",
                            _ => "exec opencode \"$@\"",
                        };
                        argv.extend([
                            "sh".to_string(),
                            if *mode == WslMode::LoginShell {
                                "-lc".to_string()
                            } else {
                                "-c".to_string()
                            },
                            script.to_string(),
                            "sh".to_string(),
                        ]);
                        argv.extend(args.iter().map(|s| (*s).to_string()));
                    }
                }
                run_command(PathBuf::from("wsl.exe"), argv).await
            }
        }
    }

    /// `None` means the OpenCode CLI is unavailable (so a legacy v1 file may
    /// be read); `Some(rows)` means the v2 CLI answered and is authoritative
    /// even when empty (never resurrect a stale v1 `auth.json`).
    async fn list_and_export(&self) -> Option<Vec<NamedCredential>> {
        let raw = match self.run(&["auth", "list", "--format", "json"]).await {
            Ok(raw) => raw,
            Err(err) if cli_unavailable(&err) => return None,
            Err(_) => return Some(Vec::new()),
        };
        let text = std::str::from_utf8(&raw).ok()?;
        let metas = parse_auth_list(text).ok()?;
        let mut ids: Vec<(String, String)> = Vec::new();
        for m in metas {
            if valid_integration_id(&m.integration_id)
                && !ids.iter().any(|(id, _)| id == &m.integration_id)
            {
                ids.push((m.integration_id, m.name));
            }
        }
        let mut out = Vec::new();
        for (id, name) in ids {
            if let Ok(bytes) = self.run(&["auth", "export", &id]).await {
                if let Ok(text) = std::str::from_utf8(&bytes) {
                    if let Ok(creds) = parse_auth_export(text) {
                        out.extend(creds.into_iter().map(|cred| NamedCredential {
                            integration_name: name.clone(),
                            cred,
                        }));
                    }
                }
            }
        }
        Some(out)
    }
}

/// Exit 127 = command not found inside the distro; spawn failure = `wsl.exe`
/// or the binary missing. Other non-zero exits mean the CLI ran and failed.
fn cli_unavailable(err: &str) -> bool {
    matches!(err, "exit 127" | "spawn failed")
}

async fn wsl_distros() -> Vec<String> {
    match run_command(
        PathBuf::from("wsl.exe"),
        vec!["-l".to_string(), "-q".to_string()],
    )
    .await
    {
        Ok(bytes) => parse_wsl_distro_list(&bytes),
        Err(_) => Vec::new(),
    }
}

async fn read_legacy_wsl(distro: &str) -> Vec<OpenCodeExportedCredential> {
    let mut argv = vec!["-d".to_string(), distro.to_string(), "--".to_string()];
    argv.extend([
        "sh".to_string(),
        "-c".to_string(),
        "cat \"${XDG_DATA_HOME:-$HOME/.local/share}/opencode/auth.json\"".to_string(),
    ]);
    match run_command(PathBuf::from("wsl.exe"), argv).await {
        Ok(bytes) => std::str::from_utf8(&bytes)
            .map(parse_legacy_auth_json)
            .unwrap_or_default(),
        Err(_) => Vec::new(),
    }
}

async fn discover_wsl_distro(distro: &str) -> Vec<OpenCodeDiscoveredAccount> {
    let env = OpenCodeEnvironment::Wsl(distro.to_string());
    for mode in WslMode::ALL {
        if let Some(rows) = (OpencodeRunner::Wsl {
            distro: distro.to_string(),
            mode,
        })
        .list_and_export()
        .await
        {
            return discovered_from_named(&env, rows);
        }
    }
    discovered_from_named(&env, legacy_named(read_legacy_wsl(distro).await))
}

/// Scan the host (Windows) and every WSL distro for OpenCode credentials.
/// Returns secret-free metadata for the Settings import preview.
pub async fn discover_opencode() -> Vec<OpenCodeDiscoveredAccount> {
    let mut rows = Vec::new();
    let host_env = OpenCodeEnvironment::Windows;
    let host_rows = match host_opencode_bin() {
        Some(bin) => match OpencodeRunner::Host(bin).list_and_export().await {
            Some(rows) => rows,
            None => legacy_named(read_legacy_host()),
        },
        None => legacy_named(read_legacy_host()),
    };
    rows.extend(discovered_from_named(&host_env, host_rows));

    for distro in wsl_distros().await {
        rows.extend(discover_wsl_distro(&distro).await);
    }
    dedupe_discovered(rows)
}

/// Re-read one integration's credentials inside `service` (never from the UI).
async fn export_for_request(req: &OpenCodeImportRequest) -> Vec<OpenCodeExportedCredential> {
    if !valid_integration_id(&req.integration_id) {
        return Vec::new();
    }
    let Some(env) = OpenCodeEnvironment::from_id(&req.environment) else {
        return Vec::new();
    };
    match env {
        OpenCodeEnvironment::Windows => {
            if let Some(bin) = host_opencode_bin() {
                // The v2 CLI is installed: its answer (or failure) is
                // authoritative; never fall back to a stale v1 file.
                return match OpencodeRunner::Host(bin)
                    .run(&["auth", "export", &req.integration_id])
                    .await
                {
                    Ok(bytes) => std::str::from_utf8(&bytes)
                        .ok()
                        .and_then(|text| parse_auth_export(text).ok())
                        .unwrap_or_default(),
                    Err(_) => Vec::new(),
                };
            }
            read_legacy_host()
                .into_iter()
                .filter(|c| c.integration_id == req.integration_id)
                .collect()
        }
        OpenCodeEnvironment::Wsl(distro) => {
            for mode in WslMode::ALL {
                let out = OpencodeRunner::Wsl {
                    distro: distro.clone(),
                    mode,
                }
                .run(&["auth", "export", &req.integration_id])
                .await;
                match out {
                    Ok(bytes) => {
                        return std::str::from_utf8(&bytes)
                            .ok()
                            .and_then(|text| parse_auth_export(text).ok())
                            .unwrap_or_default();
                    }
                    Err(err) if cli_unavailable(&err) => continue,
                    Err(_) => return Vec::new(),
                }
            }
            read_legacy_wsl(&distro)
                .await
                .into_iter()
                .filter(|c| c.integration_id == req.integration_id)
                .collect()
        }
    }
}

/// Find an already-imported account for the same OpenCode connection so an
/// explicit re-import renews its credential instead of minting a duplicate.
fn existing_local_account(
    settings: &crate::settings::AppSettings,
    env: &OpenCodeEnvironment,
    integration_id: &str,
    connection_id: &str,
) -> Option<String> {
    let env_id = env.id();
    settings.local_accounts.iter().find_map(|(key, src)| {
        if src.connector == "opencode"
            && src.environment == env_id
            && src.integration_id == integration_id
            && src.connection_id == connection_id
        {
            key.strip_prefix("opencode:").map(str::to_string)
        } else {
            None
        }
    })
}

/// Ensure the account registry row and its source metadata exist together
/// before `normalized()` runs: `store_tokens_for` already registers new
/// accounts service-side, and this explicit upsert guarantees a first-time
/// import can never be pruned as an orphan even if that registration failed.
fn upsert_local_account_registration(
    settings: &mut crate::settings::AppSettings,
    account_id: &str,
    label: String,
    source: LocalAccountSource,
) {
    let vault = ProviderId::OpenCode.vault_id();
    match settings
        .provider_accounts
        .iter_mut()
        .find(|a| a.provider == vault && a.id == account_id)
    {
        Some(meta) => meta.label = Some(label),
        None => settings
            .provider_accounts
            .push(crate::settings::AccountMeta {
                provider: vault.to_string(),
                id: account_id.to_string(),
                label: Some(label),
                widget_hidden: false,
            }),
    }
    let key = local_account_key(ProviderId::OpenCode, account_id);
    settings.local_accounts.insert(key, source);
}

/// Import the selected OpenCode connections into the OS vault as `OpenCode`
/// accounts, then refresh snapshots so the panel updates immediately.
pub async fn import_opencode_accounts(
    state: &Arc<AppState>,
    requests: Vec<OpenCodeImportRequest>,
) -> Result<usize, String> {
    let mut imported = 0usize;
    let mut failure: Option<String> = None;
    for req in requests.into_iter().take(MAX_ACCOUNTS_PER_PROVIDER) {
        let Some(env) = OpenCodeEnvironment::from_id(&req.environment) else {
            continue;
        };
        let creds = export_for_request(&req).await;
        let Some(cred) = creds.into_iter().find(|c| {
            c.connection_id == req.connection_id || c.integration_id == req.connection_id
        }) else {
            failure = Some("OpenCode credential could not be read".to_string());
            break;
        };
        let is_oauth = cred.secret.is_oauth();
        let Some(upstream) = upstream_for(&cred.integration_id, is_oauth) else {
            continue;
        };
        let auth_method = if is_oauth { "oauth" } else { "key" }.to_string();
        let label = format_account_label(&cred.label, &env);
        let prior = current_settings(state);
        let existing_account =
            existing_local_account(&prior, &env, &cred.integration_id, &cred.connection_id);
        let account_id = match existing_account {
            Some(id) => {
                if !account_slot_available(state, ProviderId::OpenCode, &id) {
                    failure = Some("account limit reached for provider".to_string());
                    break;
                }
                id
            }
            None => {
                if !account_slot_available(state, ProviderId::OpenCode, "acc-new") {
                    failure = Some("account limit reached for provider".to_string());
                    break;
                }
                let existing: HashSet<String> = prior
                    .provider_accounts
                    .iter()
                    .filter(|a| a.provider == ProviderId::OpenCode.vault_id())
                    .map(|a| a.id.clone())
                    .collect();
                let id = new_local_account_id(&existing);
                if has_stored_credential(state, ProviderId::OpenCode, &id) {
                    continue;
                }
                id
            }
        };
        let tokens = cred.secret.into_token_set();
        if let Err(err) = store_tokens_for(state, ProviderId::OpenCode, &account_id, &tokens) {
            failure = Some(err);
            break;
        }

        let mut settings = current_settings(state);
        upsert_local_account_registration(
            &mut settings,
            &account_id,
            label.clone(),
            LocalAccountSource {
                connector: "opencode".to_string(),
                environment: env.id(),
                integration_id: cred.integration_id.clone(),
                connection_id: cred.connection_id.clone(),
                upstream: upstream.vault_id().to_string(),
                auth_method,
            },
        );
        if let Err(err) = settings_update(
            state,
            SettingsPatch {
                provider_accounts: Some(settings.provider_accounts),
                local_accounts: Some(settings.local_accounts),
                ..Default::default()
            },
        ) {
            failure = Some(err);
            break;
        }
        imported += 1;
    }
    // Refresh even on a partial batch (e.g. cap hit after earlier imports)
    // so newly persisted accounts never stay invisible until the next tick.
    if imported > 0 {
        let _ = compute_snapshots_fresh(state).await;
    }
    match failure {
        Some(err) => Err(err),
        None => Ok(imported),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_label_is_truncated_on_char_boundaries() {
        let env = OpenCodeEnvironment::Wsl("Ubuntu".to_string());
        let label = format_account_label("Kimi For Coding (kimi.ai) — cuenta personal", &env);
        assert!(label.chars().count() <= MAX_ACCOUNT_LABEL_CHARS);
        assert!(label.ends_with("WSL · Ubuntu") || label.contains("Kimi For Coding"));
    }

    #[test]
    fn generated_account_ids_match_vault_allowlist() {
        let mut seen = HashSet::new();
        for _ in 0..32 {
            let id = new_local_account_id(&seen);
            assert!(id.starts_with("acc-") && id.len() == 20);
            assert!(id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')));
            assert!(seen.insert(id));
        }
    }

    #[test]
    fn discovery_rows_never_carry_secrets_and_flag_unsupported() {
        let env = OpenCodeEnvironment::Windows;
        let creds = parse_auth_export(
            r#"[
              {"id":"c1","integrationID":"kimi-code-plan-global","label":"Kimi","active":true,"value":{"type":"api","key":"sk-secret"}},
              {"id":"c2","integrationID":"meta","label":"Meta","active":true,"value":{"type":"api","key":"meta-secret"}}
            ]"#,
        )
        .unwrap();
        let rows = discovered_from_named(&env, legacy_named(creds));
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].upstream.as_deref(), Some("kimi"));
        assert_eq!(rows[1].upstream, None);
        let debug = format!("{rows:?}");
        assert!(!debug.contains("sk-secret") && !debug.contains("meta-secret"));
    }

    #[test]
    fn integration_id_allowlist_blocks_shell_metacharacters() {
        assert!(valid_integration_id("kimi-code-plan-global"));
        assert!(!valid_integration_id("openai; rm -rf /"));
        assert!(!valid_integration_id("$(whoami)"));
        assert!(!valid_integration_id(""));
        assert!(!valid_integration_id("--help"));
        assert!(!valid_integration_id("-x"));
    }

    #[test]
    fn reimport_finds_existing_local_account_for_renewal() {
        use crate::settings::{AccountMeta, AppSettings, LocalAccountSource};
        let mut s = AppSettings::default();
        s.provider_accounts.push(AccountMeta {
            provider: "opencode".into(),
            id: "acc-existing".into(),
            label: None,
            widget_hidden: false,
        });
        s.local_accounts.insert(
            "opencode:acc-existing".into(),
            LocalAccountSource {
                connector: "opencode".into(),
                environment: "wsl:Ubuntu".into(),
                integration_id: "anthropic".into(),
                connection_id: "cred_1".into(),
                upstream: "claude".into(),
                auth_method: "oauth".into(),
            },
        );
        let s = s.normalized();
        let env = OpenCodeEnvironment::Wsl("Ubuntu".into());
        assert_eq!(
            existing_local_account(&s, &env, "anthropic", "cred_1").as_deref(),
            Some("acc-existing")
        );
        assert_eq!(
            existing_local_account(&s, &env, "anthropic", "cred_2"),
            None
        );
        assert_eq!(
            existing_local_account(&s, &OpenCodeEnvironment::Windows, "anthropic", "cred_1"),
            None
        );
    }

    #[cfg(unix)]
    fn temp_dir_for(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "omnibar-opencode-test-{}-{name}",
            std::process::id()
        ))
    }

    #[cfg(unix)]
    fn temp_script(name: &str, body: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp_dir_for(name);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("opencode");
        std::fs::write(&path, body).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[test]
    fn real_v2_5_1_export_shape_maps_kimi_without_leaking_key() {
        // Captured shape from OpenCode v2.5.1 (`type: "key"`, `cred_*` id).
        let key72 = "k".repeat(72);
        let export = format!(
            r#"[{{"id":"cred_150c48664001xvXhvatb8A922A","integrationID":"kimi-code-plan-global","label":"Kimi For Coding (kimi.ai)","active":true,"value":{{"type":"key","key":"{key72}"}}}}]"#
        );
        let creds = parse_auth_export(&export).unwrap();
        let rows = discovered_from_named(
            &OpenCodeEnvironment::Windows,
            creds
                .into_iter()
                .map(|cred| NamedCredential {
                    integration_name: "Kimi For Coding (kimi.ai)".to_string(),
                    cred,
                })
                .collect(),
        );
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].upstream.as_deref(), Some("kimi"));
        assert_eq!(rows[0].connection_id, "cred_150c48664001xvXhvatb8A922A");
        assert!(!format!("{rows:?}").contains(&key72));
    }

    #[test]
    fn first_import_registration_survives_normalize() {
        let mut s = crate::settings::AppSettings::default();
        upsert_local_account_registration(
            &mut s,
            "acc-first123456789",
            "Kimi · WSL · Ubuntu".to_string(),
            LocalAccountSource {
                connector: "opencode".into(),
                environment: "wsl:Ubuntu".into(),
                integration_id: "kimi-code-plan-global".into(),
                connection_id: "cred_01".into(),
                upstream: "kimi".into(),
                auth_method: "key".into(),
            },
        );
        let n = s.normalized();
        assert_eq!(n.provider_accounts.len(), 1);
        assert_eq!(n.provider_accounts[0].id, "acc-first123456789");
        assert!(n.local_accounts.contains_key("opencode:acc-first123456789"));
    }

    #[cfg(unix)]
    struct EnvGuard {
        path: Option<std::ffi::OsString>,
        home: Option<std::ffi::OsString>,
    }

    #[cfg(unix)]
    impl Drop for EnvGuard {
        fn drop(&mut self) {
            match self.path.take() {
                Some(p) => std::env::set_var("PATH", p),
                None => std::env::remove_var("PATH"),
            }
            match self.home.take() {
                Some(h) => std::env::set_var("HOME", h),
                None => std::env::remove_var("HOME"),
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn runner_executes_cli_export_and_drops_refresh_token() {
        let script = temp_script(
            "export",
            r#"#!/bin/sh
if [ "$1" = "auth" ] && [ "$2" = "list" ]; then
  printf '%s' '[{"id":"anthropic","name":"Anthropic","connections":[{"type":"credential","id":"c1","label":"Work","method":"oauth"}]}]'
elif [ "$1" = "auth" ] && [ "$2" = "export" ]; then
  printf '%s' '[{"id":"c1","integrationID":"anthropic","label":"Work","active":true,"value":{"type":"oauth","access":"at-live","refresh":"rt-must-not-survive","expires":1761735358000}}]'
fi
"#,
        );
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let creds = rt
            .block_on(OpencodeRunner::Host(script.clone()).list_and_export())
            .expect("v2 CLI available");
        let _ = std::fs::remove_dir_all(temp_dir_for("export"));
        assert_eq!(creds.len(), 1);
        assert_eq!(creds[0].integration_name, "Anthropic");
        assert_eq!(creds[0].cred.connection_id, "c1");
        assert!(!format!("{creds:?}").contains("rt-must-not-survive"));
    }

    #[cfg(unix)]
    #[test]
    fn wsl_runner_finds_opencode_installed_only_in_home_bin() {
        use std::os::unix::fs::PermissionsExt;
        use std::sync::Mutex;
        static ENV_LOCK: Mutex<()> = Mutex::new(());
        let _guard = ENV_LOCK.lock().unwrap();

        let root =
            std::env::temp_dir().join(format!("omnibar-wsl-home-bin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let fake_home = root.join("home");
        let fake_bin = root.join("bin");
        std::fs::create_dir_all(fake_home.join(".opencode/bin")).unwrap();
        std::fs::create_dir_all(&fake_bin).unwrap();
        std::fs::write(
            fake_home.join(".bashrc"),
            "export PATH=\"$HOME/.opencode/bin:$PATH\"\n",
        )
        .unwrap();

        let real_opencode = fake_home.join(".opencode/bin/opencode");
        std::fs::write(
            &real_opencode,
            r#"#!/bin/sh
if [ "$1" = "auth" ] && [ "$2" = "list" ]; then
  printf '%s' '[{"id":"kimi-code-plan-global","name":"Kimi For Coding (kimi.ai)","connections":[{"type":"credential","id":"c1","label":"Kimi","method":"key"}]}]'
elif [ "$1" = "auth" ] && [ "$2" = "export" ]; then
  printf '%s' '[{"id":"c1","integrationID":"kimi-code-plan-global","label":"Kimi","active":true,"value":{"type":"api","key":"sk-test"}}]'
fi
"#,
        )
        .unwrap();
        std::fs::set_permissions(&real_opencode, std::fs::Permissions::from_mode(0o755)).unwrap();

        // Fake wsl.exe: runs the command after `--` with a default PATH that
        // excludes ~/.opencode/bin (as Windows wsl.exe does for non-login shells).
        let fake_wsl = fake_bin.join("wsl.exe");
        std::fs::write(
            &fake_wsl,
            "#!/bin/sh\nwhile [ $# -gt 0 ] && [ \"$1\" != \"--\" ]; do shift; done\nshift\nPATH=/usr/bin:/bin exec \"$@\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&fake_wsl, std::fs::Permissions::from_mode(0o755)).unwrap();

        let _env_guard = EnvGuard {
            path: std::env::var_os("PATH"),
            home: std::env::var_os("HOME"),
        };
        let mut paths = vec![fake_bin.clone()];
        if let Some(p) = &_env_guard.path {
            paths.extend(std::env::split_paths(p));
        }
        std::env::set_var("PATH", std::env::join_paths(paths).unwrap());
        std::env::set_var("HOME", &fake_home);

        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let found = rt.block_on(discover_wsl_distro("Ubuntu"));
        drop(_env_guard);
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(
            found.len(),
            1,
            "WSL discovery missed ~/.opencode/bin/opencode (S4 fallback)"
        );
        assert_eq!(found[0].integration_name, "Kimi For Coding (kimi.ai)");
        assert_eq!(found[0].upstream.as_deref(), Some("kimi"));
    }

    #[cfg(unix)]
    #[test]
    fn runner_does_not_hang_when_grandchild_inherits_stdout() {
        let script = temp_script("grandchild", "#!/bin/sh\nsleep 5 &\nprintf '[]'\nexit 0\n");
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let started = std::time::Instant::now();
        let res = rt.block_on(run_command_with_timeout(
            script,
            vec!["auth".into(), "list".into()],
            Duration::from_secs(4),
        ));
        let elapsed = started.elapsed();
        let _ = std::fs::remove_dir_all(temp_dir_for("grandchild"));
        assert!(
            elapsed < Duration::from_secs(3),
            "stdout drain blocked on grandchild pipe for {elapsed:?}"
        );
        assert!(res.is_err());
    }

    #[cfg(unix)]
    #[test]
    fn runner_kills_hung_child_on_timeout() {
        let script = temp_script("hang", "#!/bin/sh\nsleep 5\n");
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let started = std::time::Instant::now();
        let res = rt.block_on(run_command_with_timeout(
            script,
            vec!["auth".into(), "list".into()],
            Duration::from_millis(180),
        ));
        assert!(res.is_err());
        assert!(started.elapsed() < Duration::from_secs(2));
        let _ = std::fs::remove_dir_all(
            std::env::temp_dir().join(format!("omnibar-opencode-test-{}-hang", std::process::id())),
        );
    }
}
