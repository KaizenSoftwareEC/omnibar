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
#[cfg(windows)]
use core::connectors::opencode::parse_wsl_distro_list;
use core::connectors::opencode::{
    parse_auth_export, parse_auth_list, parse_legacy_auth_json, upstream_for, OpenCodeEnvironment,
    OpenCodeExportedCredential,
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

fn discovered_from_export(
    env: &OpenCodeEnvironment,
    integration_name: &str,
    creds: Vec<OpenCodeExportedCredential>,
) -> Vec<OpenCodeDiscoveredAccount> {
    creds
        .into_iter()
        .map(|c| {
            let is_oauth = c.secret.is_oauth();
            let upstream =
                upstream_for(&c.integration_id, is_oauth).map(|p| p.vault_id().to_string());
            OpenCodeDiscoveredAccount {
                environment: env.id(),
                environment_label: env.display_label(),
                integration_id: c.integration_id,
                integration_name: integration_name.to_string(),
                connection_id: c.connection_id,
                label: c.label,
                auth_method: if is_oauth { "oauth" } else { "key" }.to_string(),
                upstream,
                active: c.active,
            }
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
        let reader = std::thread::spawn(move || {
            let mut buf = Vec::new();
            let mut limited = std::io::Read::take(&mut stdout, MAX_STDOUT_BYTES);
            let _ = std::io::Read::read_to_end(&mut limited, &mut buf);
            buf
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
                    std::thread::sleep(Duration::from_millis(40));
                }
                Err(_) => return Err("wait failed".to_string()),
            }
        };
        let out = reader.join().unwrap_or_default();
        if !status.success() {
            return Err(format!("exit {}", status.code().unwrap_or(-1)));
        }
        Ok(out)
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

/// How to invoke OpenCode inside one target environment.
#[derive(Debug, Clone)]
enum OpencodeRunner {
    Host(PathBuf),
    Wsl { distro: String, login_shell: bool },
}

impl OpencodeRunner {
    async fn run(&self, args: &[&str]) -> Result<Vec<u8>, String> {
        match self {
            Self::Host(bin) => {
                run_command(bin.clone(), args.iter().map(|s| (*s).to_string()).collect()).await
            }
            Self::Wsl {
                distro,
                login_shell,
            } => {
                let mut argv = vec!["-d".to_string(), distro.clone(), "--".to_string()];
                if *login_shell {
                    // Fixed script; arguments arrive as positional params so
                    // neither distro nor integration ids touch shell syntax.
                    let script = format!("exec opencode {}", shell_join_fixed(args));
                    argv.extend(["sh".to_string(), "-lc".to_string(), script]);
                } else {
                    argv.push("opencode".to_string());
                    argv.extend(args.iter().map(|s| (*s).to_string()));
                }
                run_command(PathBuf::from("wsl.exe"), argv).await
            }
        }
    }

    async fn list_and_export(&self) -> Vec<OpenCodeExportedCredential> {
        let Ok(raw) = self.run(&["auth", "list", "--format", "json"]).await else {
            return Vec::new();
        };
        let Ok(text) = std::str::from_utf8(&raw) else {
            return Vec::new();
        };
        let Ok(metas) = parse_auth_list(text) else {
            return Vec::new();
        };
        let mut ids: Vec<String> = Vec::new();
        for m in metas {
            if valid_integration_id(&m.integration_id) && !ids.contains(&m.integration_id) {
                ids.push(m.integration_id);
            }
        }
        let mut out = Vec::new();
        for id in ids {
            if let Ok(bytes) = self.run(&["auth", "export", &id]).await {
                if let Ok(text) = std::str::from_utf8(&bytes) {
                    if let Ok(mut creds) = parse_auth_export(text) {
                        out.append(&mut creds);
                    }
                }
            }
        }
        out
    }
}

fn shell_join_fixed(args: &[&str]) -> String {
    // Only called with literal flags and validated `[A-Za-z0-9._-]` ids.
    args.iter()
        .map(|a| {
            if a.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
            {
                (*a).to_string()
            } else {
                "''".to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

async fn discover_environment(
    env: &OpenCodeEnvironment,
    runner: &OpencodeRunner,
) -> Vec<OpenCodeDiscoveredAccount> {
    let creds = runner.list_and_export().await;
    if !creds.is_empty() {
        return discovered_from_export(env, "OpenCode", creds);
    }
    Vec::new()
}

#[cfg(windows)]
fn wsl_distros() -> Vec<String> {
    let mut cmd = Command::new("wsl.exe");
    cmd.args(["-l", "-q"])
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    match cmd.output() {
        Ok(out) if out.status.success() => parse_wsl_distro_list(&out.stdout),
        _ => Vec::new(),
    }
}

#[cfg(not(windows))]
fn wsl_distros() -> Vec<String> {
    Vec::new()
}

/// Scan the host (Windows) and every WSL distro for OpenCode credentials.
/// Returns secret-free metadata for the Settings import preview.
pub async fn discover_opencode() -> Vec<OpenCodeDiscoveredAccount> {
    let mut rows = Vec::new();
    let host_env = OpenCodeEnvironment::Windows;
    let host_creds = match host_opencode_bin() {
        Some(bin) => {
            let mut creds = OpencodeRunner::Host(bin).list_and_export().await;
            if creds.is_empty() {
                creds = read_legacy_host();
            }
            creds
        }
        None => read_legacy_host(),
    };
    rows.extend(discovered_from_export(&host_env, "OpenCode", host_creds));

    for distro in wsl_distros() {
        let env = OpenCodeEnvironment::Wsl(distro.clone());
        let mut found = discover_environment(
            &env,
            &OpencodeRunner::Wsl {
                distro: distro.clone(),
                login_shell: false,
            },
        )
        .await;
        if found.is_empty() {
            found = discover_environment(
                &env,
                &OpencodeRunner::Wsl {
                    distro: distro.clone(),
                    login_shell: true,
                },
            )
            .await;
        }
        rows.extend(found);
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
                let out = OpencodeRunner::Host(bin)
                    .run(&["auth", "export", &req.integration_id])
                    .await;
                if let Ok(bytes) = out {
                    if let Ok(text) = std::str::from_utf8(&bytes) {
                        if let Ok(creds) = parse_auth_export(text) {
                            if !creds.is_empty() {
                                return creds;
                            }
                        }
                    }
                }
            }
            read_legacy_host()
                .into_iter()
                .filter(|c| c.integration_id == req.integration_id)
                .collect()
        }
        OpenCodeEnvironment::Wsl(distro) => {
            #[cfg(windows)]
            {
                for login_shell in [false, true] {
                    let out = OpencodeRunner::Wsl {
                        distro: distro.clone(),
                        login_shell,
                    }
                    .run(&["auth", "export", &req.integration_id])
                    .await;
                    if let Ok(bytes) = out {
                        if let Ok(text) = std::str::from_utf8(&bytes) {
                            if let Ok(creds) = parse_auth_export(text) {
                                if !creds.is_empty() {
                                    return creds;
                                }
                            }
                        }
                    }
                }
            }
            let _ = distro;
            Vec::new()
        }
    }
}

/// Import the selected OpenCode connections into the OS vault as `OpenCode`
/// accounts, then refresh snapshots so the panel updates immediately.
pub async fn import_opencode_accounts(
    state: &Arc<AppState>,
    requests: Vec<OpenCodeImportRequest>,
) -> Result<usize, String> {
    let mut imported = 0usize;
    for req in requests.into_iter().take(MAX_ACCOUNTS_PER_PROVIDER) {
        let Some(env) = OpenCodeEnvironment::from_id(&req.environment) else {
            continue;
        };
        let creds = export_for_request(&req).await;
        let Some(cred) = creds.into_iter().find(|c| {
            c.connection_id == req.connection_id || c.integration_id == req.connection_id
        }) else {
            continue;
        };
        let is_oauth = cred.secret.is_oauth();
        let Some(upstream) = upstream_for(&cred.integration_id, is_oauth) else {
            continue;
        };
        if !account_slot_available(state, ProviderId::OpenCode, "acc-new") {
            return Err("account limit reached for provider".to_string());
        }
        let existing: HashSet<String> = current_settings(state)
            .provider_accounts
            .iter()
            .filter(|a| a.provider == ProviderId::OpenCode.vault_id())
            .map(|a| a.id.clone())
            .collect();
        let account_id = new_local_account_id(&existing);
        if has_stored_credential(state, ProviderId::OpenCode, &account_id) {
            continue;
        }
        let label = format_account_label(&cred.label, &env);
        let tokens = cred.secret.into_token_set();
        store_tokens_for(state, ProviderId::OpenCode, &account_id, &tokens)?;

        let mut settings = current_settings(state);
        for meta in settings
            .provider_accounts
            .iter_mut()
            .filter(|a| a.provider == ProviderId::OpenCode.vault_id() && a.id == account_id)
        {
            meta.label = Some(label.clone());
        }
        let key = local_account_key(ProviderId::OpenCode, &account_id);
        settings.local_accounts.insert(
            key,
            LocalAccountSource {
                connector: "opencode".to_string(),
                environment: env.id(),
                integration_id: cred.integration_id.clone(),
                connection_id: cred.connection_id.clone(),
                upstream: upstream.vault_id().to_string(),
            },
        );
        settings_update(
            state,
            SettingsPatch {
                provider_accounts: Some(settings.provider_accounts),
                local_accounts: Some(settings.local_accounts),
                ..Default::default()
            },
        )?;
        imported += 1;
    }
    if imported > 0 {
        let _ = compute_snapshots_fresh(state).await;
    }
    Ok(imported)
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
        let rows = discovered_from_export(&env, "OpenCode", creds);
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
        let creds = rt.block_on(OpencodeRunner::Host(script.clone()).list_and_export());
        let _ = std::fs::remove_dir_all(temp_dir_for("export"));
        assert_eq!(creds.len(), 1);
        assert_eq!(creds[0].connection_id, "c1");
        assert!(!format!("{creds:?}").contains("rt-must-not-survive"));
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
