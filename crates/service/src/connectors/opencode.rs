//! Pure local OpenCode reader across the host (Windows) and WSL distros
//! (S1, S3, S4 — revised in L9).
//!
//! Boundaries:
//! - NEVER exports credentials, reads `auth.json`, touches the OS vault, or
//!   queries third-party provider quota APIs.
//! - Reads OpenCode Go / Console limits via `opencode api GET
//!   /api/experimental/usage/limits` (best-effort; requires Console sign-in)
//!   and local token/cost usage via `opencode stats --json` (no sign-in).
//! - Background refresh passes `allow_wake = false`: stopped WSL distros are
//!   never started just to read stats.
//! - Subprocess stdout is never logged.

use super::opencode_db::{
    host_opencode_db, read_opencode_db, read_opencode_snapshot_db, wsl_opencode_db_unc,
    OpenCodeDbStats,
};
use crate::pipeline::{accept_snapshot, now_unix, snapshot_from_error, FetchError};
use crate::settings::{
    current_settings, local_account_key, settings_update, AppSettings, LocalAccountSource,
    SettingsPatch, MAX_ACCOUNT_LABEL_CHARS,
};
use crate::state::AppState;
use core::connectors::opencode::{
    build_local_snapshot, opencode_model_shares, parse_failed_free_sessions,
    parse_free_limit_from_messages, parse_usage_limits, parse_usage_stats, parse_wsl_db_probe_json,
    parse_wsl_distro_list, parse_wsl_snapshot_probe_json, wsl_db_probe_py, wsl_snapshot_probe_py,
    OpenCodeEnvironment, OpenCodeFreeLimit, OpenCodeLimits, OpenCodeLocalData, OpenCodeModelShare,
    OpenCodeUsageSeries, WslSnapshotProbe,
};
use core::{ProviderId, ProviderSnapshot};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const COMMAND_TIMEOUT: Duration = Duration::from_secs(12);
const MAX_STDOUT_BYTES: u64 = 4 * 1024 * 1024;

const LIMITS_PATH: &str = "/api/experimental/usage/limits";

/// Secret-free description of one detected OpenCode environment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OpenCodeEnvironmentInfo {
    pub environment: String,
    pub environment_label: String,
    pub running: bool,
    pub console_signed_in: bool,
    pub already_added: bool,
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
        // direct child; bound the pipe drain so inherited handles never hang.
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
    /// `HomeBin` first: OpenCode's official installer puts the binary in
    /// `~/.opencode/bin` (not on the non-interactive WSL PATH), so probing
    /// `Direct` first wastes two failing subprocess spawns every refresh.
    const ALL: [Self; 3] = [Self::HomeBin, Self::Direct, Self::LoginShell];
}

struct LocalReadResult {
    data: OpenCodeLocalData,
    series: Option<OpenCodeUsageSeries>,
    model_shares: Option<Vec<OpenCodeModelShare>>,
}

/// How to invoke OpenCode inside one target environment.
#[derive(Debug, Clone)]
enum OpencodeRunner {
    Host(PathBuf),
    Wsl { distro: String, mode: WslMode },
}

/// Strict allowlist for arguments forwarded through `wsl.exe` (whose outer
/// shell expands `$@` unquoted). Spaces, quotes, `$`, backticks and shell
/// separators are rejected outright.
fn wsl_safe_arg(arg: &str) -> bool {
    !arg.is_empty()
        && arg.chars().count() <= 256
        && arg.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/' | '?' | '=' | ':' | ',')
        })
}

/// Build the `wsl.exe` argv for one OpenCode invocation.
///
/// Verified live with a cross-compiled Rust probe against Windows `wsl.exe`
/// under `CREATE_NO_WINDOW` (GUI subsystem, matching `gpui.exe`):
/// `Command::args(["sh", "-c", "exec $HOME/.opencode/bin/opencode stats ..."])`
/// returns exit 0 + full JSON because Rust's Windows `Command` automatically
/// wraps space-containing args in quotes. Adding literal `"` ourselves makes
/// Rust escape them (`\"...\"`) and breaks `wsl.exe` (exit 127, empty stdout).
/// Arguments are strictly allowlisted by `wsl_safe_arg` (no spaces, quotes,
/// `$` or separators), so joining them with spaces cannot inject shell syntax.
fn wsl_opencode_argv(distro: &str, mode: WslMode, args: &[&str]) -> Result<Vec<String>, String> {
    if !wsl_safe_arg(distro) || args.iter().any(|a| !wsl_safe_arg(a)) {
        return Err("unsafe wsl argument".to_string());
    }
    let mut argv = vec!["-d".to_string(), distro.to_string(), "--".to_string()];
    let joined = args.join(" ");
    match mode {
        WslMode::Direct => {
            argv.push("opencode".to_string());
            argv.extend(args.iter().map(|s| (*s).to_string()));
        }
        WslMode::HomeBin => {
            argv.extend([
                "sh".to_string(),
                "-c".to_string(),
                format!("exec $HOME/.opencode/bin/opencode {joined}"),
            ]);
        }
        WslMode::LoginShell => {
            // `bash -lc` reads `~/.bashrc`, where OpenCode's installer and
            // npm/bun shims add their bin directories (`sh` may be dash).
            argv.extend([
                "bash".to_string(),
                "-lc".to_string(),
                format!("exec opencode {joined}"),
            ]);
        }
    }
    Ok(argv)
}

impl OpencodeRunner {
    async fn run(&self, args: &[&str]) -> Result<Vec<u8>, String> {
        match self {
            Self::Host(bin) => {
                run_command(bin.clone(), args.iter().map(|s| (*s).to_string()).collect()).await
            }
            Self::Wsl { distro, mode } => {
                let argv = wsl_opencode_argv(distro, *mode, args)?;
                run_command(PathBuf::from("wsl.exe"), argv).await
            }
        }
    }

    /// Read local usage stats (1d + 7d), provider-filtered SQLite prompt/429
    /// metadata, and best-effort Console/Go limits. Returns `None` when
    /// OpenCode cannot be executed or `stats` fails.
    async fn read_local_data(
        &self,
        db_path: Option<PathBuf>,
        db_linux_path: Option<&str>,
    ) -> Option<LocalReadResult> {
        // Fast path: one read-only DB pass (local file on host, or ONE
        // in-distro Python probe on WSL) instead of 4–12 CLI subprocesses.
        let now_ms = now_unix().saturating_mul(1000);
        let fast_probe: Option<WslSnapshotProbe> = match self {
            Self::Host(_) => match db_path.clone() {
                Some(path) => {
                    tokio::task::spawn_blocking(move || read_opencode_snapshot_db(&path, now_ms))
                        .await
                        .ok()
                        .flatten()
                }
                None => None,
            },
            Self::Wsl { distro, .. } => match db_linux_path {
                Some(p) => read_wsl_snapshot_probe(distro, p).await,
                None => None,
            },
        };
        if let Some(probe) = fast_probe {
            let limits = self.read_limits().await;
            let free_limit = match probe.free_limit {
                Some(l) => Some(l),
                None => self.read_free_limit(now_ms).await,
            };
            return Some(LocalReadResult {
                data: OpenCodeLocalData {
                    limits,
                    today: probe.aggregates.period_stats(false),
                    week: probe.aggregates.period_stats(true),
                    free_limit,
                    free_prompts_today: Some(probe.prompts_today),
                    free_prompts_week: Some(probe.prompts_week),
                },
                series: Some(probe.aggregates.series()),
                model_shares: Some(probe.aggregates.model_shares),
            });
        }

        // Fallback when the DB / python3 probe is unavailable.
        let today = self.run(&["stats", "--json", "--days", "1"]).await;
        let week = self.run(&["stats", "--json", "--days", "7"]).await;
        let (Ok(today_raw), Ok(week_raw)) = (today, week) else {
            return None;
        };
        let today = std::str::from_utf8(&today_raw)
            .ok()
            .and_then(|s| parse_usage_stats(s).ok())?;
        let week = std::str::from_utf8(&week_raw)
            .ok()
            .and_then(|s| parse_usage_stats(s).ok())?;
        let db = match read_db_stats(db_path).await {
            Some(stats) => Some(stats),
            None => match (self, db_linux_path) {
                (Self::Wsl { distro, .. }, Some(linux_path)) => {
                    read_wsl_db_stats(distro, linux_path).await
                }
                _ => None,
            },
        };
        // Best-effort: the local HTTP server may be stopped while SQLite
        // stats are still readable — never fail the snapshot for limits.
        let limits = self.read_limits().await;
        let free_limit = match db.and_then(|d| d.free_limit) {
            Some(limit) => Some(limit),
            None => self.read_free_limit(now_unix().saturating_mul(1000)).await,
        };
        Some(LocalReadResult {
            data: OpenCodeLocalData {
                limits,
                today,
                week,
                free_limit,
                free_prompts_today: db.map(|d| d.prompts_today),
                free_prompts_week: db.map(|d| d.prompts_week),
            },
            series: None,
            model_shares: None,
        })
    }

    async fn read_limits(&self) -> Option<OpenCodeLimits> {
        let raw = self.run(&["api", "GET", LIMITS_PATH]).await.ok()?;
        let text = std::str::from_utf8(&raw).ok()?;
        parse_usage_limits(text).ok().flatten()
    }

    /// Verified server status for the free lane: inspect ONLY terminal
    /// error metadata (`status`, `type`, `retryAfterMs`, `time.created`)
    /// of recently failed `opencode`-provider sessions. Never reads titles
    /// or message content.
    async fn read_free_limit(&self, now_ms: i64) -> Option<OpenCodeFreeLimit> {
        let raw = self
            .run(&["api", "GET", "/api/session?limit=30"])
            .await
            .ok()?;
        let text = std::str::from_utf8(&raw).ok()?;
        let ids = parse_failed_free_sessions(text, now_ms).ok()?;
        let mut best: Option<OpenCodeFreeLimit> = None;
        for id in ids {
            let path = format!("/api/session/{id}/message");
            let Ok(bytes) = self.run(&["api", "GET", &path]).await else {
                continue;
            };
            let Ok(text) = std::str::from_utf8(&bytes) else {
                continue;
            };
            if let Some(limit) = parse_free_limit_from_messages(text) {
                if best.is_none_or(|b| limit.resets_at_unix > b.resets_at_unix) {
                    best = Some(limit);
                }
            }
        }
        best
    }
}

async fn wsl_distro_list(extra_args: &[&str]) -> Vec<String> {
    let mut argv: Vec<String> = extra_args.iter().map(|s| (*s).to_string()).collect();
    argv.extend(["-q".to_string()]);
    // `wsl.exe -l -q` and `wsl.exe -l --running -q` both emit UTF-16LE and
    // `--running` returns immediately without booting the WSL VM.
    let mut full = vec!["-l".to_string()];
    full.extend(argv);
    match run_command(PathBuf::from("wsl.exe"), full).await {
        Ok(bytes) => parse_wsl_distro_list(&bytes),
        Err(_) => Vec::new(),
    }
}

async fn wsl_running_distros() -> Vec<String> {
    wsl_distro_list(&["--running"]).await
}

async fn read_db_stats(db_path: Option<PathBuf>) -> Option<OpenCodeDbStats> {
    let path = db_path?;
    tokio::task::spawn_blocking(move || {
        let now_ms = now_unix().saturating_mul(1000);
        read_opencode_db(&path, now_ms)
    })
    .await
    .ok()
    .flatten()
}

fn hex_encode(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Build the `wsl.exe` argv for the read-only Python `sqlite3` probe inside
/// the distro (used when `\\wsl.localhost` 9P cannot open the WAL DB from
/// Windows). The fixed probe script travels as hex so no quote or space in
/// the Python source ever touches `wsl.exe` tokenization.
fn wsl_db_probe_argv(distro: &str, linux_db_path: &str) -> Result<Vec<String>, String> {
    if !wsl_safe_arg(distro) || !wsl_safe_arg(linux_db_path) {
        return Err("unsafe wsl argument".to_string());
    }
    let now_ms = now_unix().saturating_mul(1000);
    let day_start_ms = crate::local_day_start_ms(now_ms / 1000);
    let week_start_ms = now_ms.saturating_sub(7 * 86_400_000);
    let hex = hex_encode(wsl_db_probe_py().as_bytes());
    Ok(vec![
        "-d".to_string(),
        distro.to_string(),
        "--".to_string(),
        "/usr/bin/python3".to_string(),
        "-c".to_string(),
        format!("import binascii;exec(binascii.unhexlify('{hex}'))"),
        linux_db_path.to_string(),
        day_start_ms.to_string(),
        week_start_ms.to_string(),
    ])
}

async fn read_wsl_snapshot_probe(distro: &str, linux_db_path: &str) -> Option<WslSnapshotProbe> {
    if !wsl_safe_arg(distro) || !wsl_safe_arg(linux_db_path) {
        return None;
    }
    let now_ms = now_unix().saturating_mul(1000);
    let day_start_ms = crate::local_day_start_ms(now_ms / 1000);
    let week_start_ms = now_ms.saturating_sub(7 * 86_400_000);
    let hex = hex_encode(wsl_snapshot_probe_py().as_bytes());
    let argv = vec![
        "-d".to_string(),
        distro.to_string(),
        "--".to_string(),
        "/usr/bin/python3".to_string(),
        "-c".to_string(),
        format!("import binascii;exec(binascii.unhexlify('{hex}'))"),
        linux_db_path.to_string(),
        day_start_ms.to_string(),
        week_start_ms.to_string(),
    ];
    let bytes = run_command(PathBuf::from("wsl.exe"), argv).await.ok()?;
    let text = std::str::from_utf8(&bytes).ok()?;
    let mut probe = parse_wsl_snapshot_probe_json(
        text,
        now_ms / 1000,
        crate::local_utc_offset_secs(now_ms / 1000),
    )
    .ok()?;
    if let Some(limit) = probe.free_limit {
        if limit.resets_at_unix.saturating_mul(1000) <= now_ms {
            probe.free_limit = None;
        }
    }
    Some(probe)
}

async fn read_wsl_db_stats(distro: &str, linux_db_path: &str) -> Option<OpenCodeDbStats> {
    let argv = wsl_db_probe_argv(distro, linux_db_path).ok()?;
    let bytes = run_command(PathBuf::from("wsl.exe"), argv).await.ok()?;
    let text = std::str::from_utf8(&bytes).ok()?;
    let parsed = parse_wsl_db_probe_json(text).ok()?;
    let now_ms = now_unix().saturating_mul(1000);
    Some(OpenCodeDbStats {
        prompts_today: parsed.prompts_today,
        prompts_week: parsed.prompts_week,
        free_limit: parsed
            .free_limit
            .filter(|l| l.resets_at_unix.saturating_mul(1000) > now_ms),
    })
}

/// Resolve the Linux path of `opencode.db` inside a WSL distro, plus its
/// `\\wsl.localhost` UNC equivalent for host-side read-only opens.
async fn resolve_wsl_db_paths(distro: &str) -> (Option<String>, Option<PathBuf>) {
    let argv = vec![
        "-d".to_string(),
        distro.to_string(),
        "--".to_string(),
        "sh".to_string(),
        "-c".to_string(),
        "printf %s ${OPENCODE_DB:-${XDG_DATA_HOME:-$HOME/.local/share}/opencode/opencode.db}"
            .to_string(),
    ];
    let Some(bytes) = run_command(PathBuf::from("wsl.exe"), argv).await.ok() else {
        return (None, None);
    };
    let Some(path) = std::str::from_utf8(&bytes).ok().map(str::trim) else {
        return (None, None);
    };
    let unc = wsl_opencode_db_unc(distro, path);
    (Some(path.to_string()), unc)
}

async fn resolve_wsl_runner(
    distro: &str,
    db_path: Option<PathBuf>,
    db_linux_path: Option<&str>,
) -> Option<OpencodeRunner> {
    for mode in WslMode::ALL {
        let runner = OpencodeRunner::Wsl {
            distro: distro.to_string(),
            mode,
        };
        if runner
            .read_local_data(db_path.clone(), db_linux_path)
            .await
            .is_some()
        {
            return Some(runner);
        }
    }
    None
}

fn already_added_environments(settings: &AppSettings) -> HashSet<String> {
    settings
        .local_accounts
        .values()
        .filter(|s| s.connector == "opencode")
        .map(|s| s.environment.clone())
        .collect()
}

/// Detect installed OpenCode environments on Windows and WSL (explicit
/// Detect click only). Returns secret-free environment metadata.
pub async fn discover_opencode_environments(state: &AppState) -> Vec<OpenCodeEnvironmentInfo> {
    let added = already_added_environments(&current_settings(state));
    let mut out = Vec::new();

    if let Some(bin) = host_opencode_bin() {
        let runner = OpencodeRunner::Host(bin);
        if let Some(data) = runner.read_local_data(host_opencode_db(), None).await {
            out.push(OpenCodeEnvironmentInfo {
                environment: OpenCodeEnvironment::Windows.id(),
                environment_label: OpenCodeEnvironment::Windows.display_label(),
                running: true,
                console_signed_in: data.data.limits.is_some(),
                already_added: added.contains("windows"),
            });
        }
    }

    let running: HashSet<String> = wsl_running_distros().await.into_iter().collect();
    for distro in wsl_distro_list(&[]).await {
        let env = OpenCodeEnvironment::Wsl(distro.clone());
        let is_running = running.contains(&distro);
        let runner = if is_running {
            let (linux_path, unc_path) = resolve_wsl_db_paths(&distro).await;
            resolve_wsl_runner(&distro, unc_path, linux_path.as_deref()).await
        } else {
            None
        };
        let console_signed_in = match &runner {
            Some(r) => r.read_limits().await.is_some(),
            None => false,
        };
        out.push(OpenCodeEnvironmentInfo {
            environment: env.id(),
            environment_label: env.display_label(),
            running: is_running,
            console_signed_in,
            already_added: added.contains(&env.id()),
        });
    }
    out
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

/// Register one OpenCode environment as a Local account (settings only —
/// never writes any secret to the OS vault).
pub async fn add_opencode_environment(
    state: &Arc<AppState>,
    environment: &str,
) -> Result<String, String> {
    let env = OpenCodeEnvironment::from_id(environment)
        .ok_or_else(|| "unknown OpenCode environment".to_string())?;
    let env_id = env.id();
    let prior = current_settings(state);
    if let Some((key, _)) = prior
        .local_accounts
        .iter()
        .find(|(_, s)| s.connector == "opencode" && s.environment == env_id)
    {
        if let Some((_, account_id)) = key.split_once(':') {
            return Ok(account_id.to_string());
        }
    }
    if !crate::http::account_slot_available(state, ProviderId::OpenCode, "acc-new") {
        return Err("account limit reached for provider".to_string());
    }
    let existing: HashSet<String> = prior
        .provider_accounts
        .iter()
        .filter(|a| a.provider == ProviderId::OpenCode.vault_id())
        .map(|a| a.id.clone())
        .collect();
    let account_id = new_local_account_id(&existing);
    let mut settings = prior;
    let label = format!("OpenCode · {}", env.display_label())
        .chars()
        .take(MAX_ACCOUNT_LABEL_CHARS)
        .collect::<String>();
    settings
        .provider_accounts
        .push(crate::settings::AccountMeta {
            provider: ProviderId::OpenCode.vault_id().to_string(),
            id: account_id.clone(),
            label: Some(label),
            widget_hidden: false,
        });
    let key = local_account_key(ProviderId::OpenCode, &account_id);
    settings.local_accounts.insert(
        key,
        LocalAccountSource {
            connector: "opencode".to_string(),
            environment: env_id,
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
    let _ = crate::pipeline::compute_snapshots_fresh(state).await;
    Ok(account_id)
}

/// Fetch one configured OpenCode environment locally. When `allow_wake` is
/// false (background refresh), stopped WSL distros are never started.
pub async fn fetch_local_snapshot(
    state: &AppState,
    account_id: &str,
    account_label: Option<String>,
    source: &LocalAccountSource,
    allow_wake: bool,
) -> ProviderSnapshot {
    let Some(env) = OpenCodeEnvironment::from_id(&source.environment) else {
        return snapshot_from_error(
            state,
            ProviderId::OpenCode,
            account_id,
            account_label,
            FetchError::Unavailable("detail.openCodeUnavailable", None),
        );
    };
    let data = match env {
        OpenCodeEnvironment::Windows => match host_opencode_bin() {
            Some(bin) => {
                OpencodeRunner::Host(bin)
                    .read_local_data(host_opencode_db(), None)
                    .await
            }
            None => None,
        },
        OpenCodeEnvironment::Wsl(distro) => {
            if !allow_wake && !wsl_running_distros().await.iter().any(|d| d == &distro) {
                return snapshot_from_error(
                    state,
                    ProviderId::OpenCode,
                    account_id,
                    account_label,
                    FetchError::Unavailable("detail.openCodeWslStopped", None),
                );
            }
            let (linux_path, unc_path) = resolve_wsl_db_paths(&distro).await;
            match resolve_wsl_runner(&distro, unc_path.clone(), linux_path.as_deref()).await {
                Some(runner) => {
                    runner
                        .read_local_data(unc_path, linux_path.as_deref())
                        .await
                }
                None => None,
            }
        }
    };
    match data {
        Some(result) => {
            if let Ok(mut cache) = state.opencode_model_cache.lock() {
                let shares = result
                    .model_shares
                    .unwrap_or_else(|| opencode_model_shares(&result.data.week));
                cache.insert(account_id.to_string(), shares);
            }
            if let Some(series) = result.series {
                if let Ok(mut cache) = state.opencode_series_cache.lock() {
                    cache.insert(account_id.to_string(), series);
                }
            }
            let snap = build_local_snapshot(account_id, account_label, &result.data, now_unix());
            accept_snapshot(state, snap)
        }
        None => snapshot_from_error(
            state,
            ProviderId::OpenCode,
            account_id,
            account_label,
            FetchError::Unavailable("detail.openCodeUnavailable", None),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn wsl_argv_passes_full_command_unquoted_for_rust_command() {
        for mode in [WslMode::HomeBin, WslMode::LoginShell] {
            let argv =
                wsl_opencode_argv("Ubuntu", mode, &["stats", "--json", "--days", "1"]).unwrap();
            let script = &argv[5];
            assert!(
                !script.contains('"') && !script.contains('\''),
                "literal quotes get double-escaped by Rust Command on Windows: {script}"
            );
            assert!(
                !script.contains("$@"),
                "positional $@ breaks under CreateNoWindow"
            );
            assert!(script.ends_with(" stats --json --days 1"));
        }
        assert!(wsl_opencode_argv("Ubuntu", WslMode::HomeBin, &["stats; rm -rf /"]).is_err());
        assert!(wsl_opencode_argv("Ubuntu", WslMode::HomeBin, &["$(whoami)"]).is_err());
        assert!(wsl_opencode_argv("Ubuntu", WslMode::HomeBin, &["a b"]).is_err());
        assert!(wsl_opencode_argv("Ubuntu", WslMode::HomeBin, &["\"/api\""]).is_err());
        assert!(wsl_opencode_argv("Ubuntu", WslMode::HomeBin, &["/api/session?limit=30"]).is_ok());
        assert!(
            wsl_opencode_argv("Ubuntu", WslMode::HomeBin, &["/api/session/ses_1/message"]).is_ok()
        );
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

    #[cfg(unix)]
    #[test]
    fn runner_reads_local_stats_without_touching_vault_or_exports() {
        let script = temp_script(
            "local-reader",
            r#"#!/bin/sh
if [ "$1" = "auth" ]; then
  echo "auth must never be called" >&2
  exit 99
fi
if [ "$1" = "stats" ]; then
  printf '%s' '{"sessions":3,"prompts":12,"tokens":{"input":1000,"output":200,"reasoning":0,"cache":{"read":3000,"write":0}},"cost":0.5,"models":[]}'
elif [ "$1" = "api" ] && [ "$3" = "/api/experimental/usage/limits" ]; then
  printf '%s' '{"location":{"directory":"/w"},"data":null}'
elif [ "$1" = "api" ] && [ "$3" = "/api/session?limit=30" ]; then
  printf '{"data":[{"id":"ses_f1","outcome":"failed","model":{"id":"muse-ember-1.1-free","providerID":"opencode"},"time":{"created":1,"updated":%s000}}]}' "$(date +%s)"
elif [ "$1" = "api" ] && [ "$3" = "/api/session/ses_f1/message" ]; then
  printf '%s' '{"data":[{"id":"m1","type":"idle","outcome":"failed","time":{"created":1796953104063},"error":{"type":"provider.free-limit","status":429,"retryAfterMs":81120000}}]}'
fi
"#,
        );
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let data = rt
            .block_on(OpencodeRunner::Host(script).read_local_data(None, None))
            .expect("local stats readable");
        let _ = std::fs::remove_dir_all(temp_dir_for("local-reader"));
        assert_eq!(data.data.today.sessions, 3);
        assert_eq!(data.data.today.total_tokens(), 4200);
        assert!(data.data.limits.is_none());
        assert_eq!(
            data.data.free_limit.map(|l| l.resets_at_unix),
            Some(1_797_034_224)
        );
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
            vec!["stats".into(), "--json".into()],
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
            vec!["stats".into(), "--json".into()],
            Duration::from_millis(180),
        ));
        assert!(res.is_err());
        assert!(started.elapsed() < Duration::from_secs(2));
        let _ = std::fs::remove_dir_all(temp_dir_for("hang"));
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
if [ "$1" = "stats" ]; then
  printf '%s' '{"sessions":1,"prompts":2,"tokens":{"input":10,"output":5,"reasoning":0,"cache":{"read":0,"write":0}},"cost":0,"models":[]}'
elif [ "$1" = "api" ]; then
  printf '%s' '{"location":{"directory":"/w"},"data":null}'
fi
"#,
        )
        .unwrap();
        std::fs::set_permissions(&real_opencode, std::fs::Permissions::from_mode(0o755)).unwrap();

        let fake_wsl = fake_bin.join("wsl.exe");
        std::fs::write(
            &fake_wsl,
            "#!/bin/sh\nwhile [ $# -gt 0 ] && [ \"$1\" != \"--\" ]; do shift; done\nshift\nif [ \"$1\" = \"sh\" ] || [ \"$1\" = \"bash\" ]; then\n  shell=\"$1\"; flag=\"$2\"; raw=\"$3\"\n  script=\"$raw\"\n  shift 3\n  PATH=/usr/bin:/bin exec \"$shell\" \"$flag\" \"$script\"\nfi\nPATH=/usr/bin:/bin exec \"$@\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&fake_wsl, std::fs::Permissions::from_mode(0o755)).unwrap();

        struct EnvGuard {
            path: Option<std::ffi::OsString>,
            home: Option<std::ffi::OsString>,
        }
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
        let found = rt.block_on(resolve_wsl_runner("Ubuntu", None, None));
        drop(_env_guard);
        let _ = std::fs::remove_dir_all(&root);
        assert!(
            found.is_some(),
            "WSL runner missed ~/.opencode/bin/opencode (S4 fallback)"
        );
    }
}
