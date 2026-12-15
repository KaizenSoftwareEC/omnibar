# Security policy

## Reporting a vulnerability

Please report suspected credential-exposure or auth-bypass issues privately
via GitHub's *Report a vulnerability* (Security advisories) on this
repository. Do not open a public issue with secrets, tokens, or raw provider
responses. Include reproduction steps with synthetic/redacted data only.

## Model

- The Rust service owns secrets and network calls; the GPUI views only
  receive sanitized snapshots (percentages, plans, balances, reset times).
- Secrets are write-only from the UI: paste-key/login flows store into
  the OS credential vault; there is intentionally no API that reads a
  secret back into the UI.
- Provider parsers are defensive: missing/renamed fields fail closed to
  last-known-good or an `UNAVAILABLE` status instead of fabricating numbers,
  and error details never include tokens or response bodies.
- OmniBar does not call Anthropic's token endpoint with Claude Code refresh
  tokens (refresh rotation can invalidate the official client's session);
  Claude support is token-import based until its own login flow is verified.
- Local connectors (`ProviderKind::Local`, starting with OpenCode) are pure
  local readers: they NEVER export credentials (`opencode auth export` is
  never called), never read `auth.json`, never read or write the OS
  credential vault, and never call third-party provider quota APIs with
  OpenCode's keys. OmniBar reads OpenCode Go / Console limits via
  `opencode api GET /api/experimental/usage/limits` (only when the user has
  signed in to OpenCode Console inside OpenCode) and local token/cost
  usage via `opencode stats --json` (no sign-in required). To filter prompt
  counts and free-limit `429` reset times strictly to `providerID ==
  "opencode"`, `service` also opens `opencode.db` with
  `SQLITE_OPEN_READ_ONLY | SQLITE_OPEN_NO_MUTEX` plus `PRAGMA query_only =
  ON` (bundled `rusqlite`, no `CREATE`/`READ_WRITE`/`URI` flags) and runs
  two queries returning only integer counts and error timestamps — prompt
  text, message content and titles are never selected. Environment
  discovery runs only on an explicit Detect click; background refresh only
  queries WSL distros that are already running (`wsl.exe -l --running -q`),
  so a stopped WSL VM is never woken up. Subprocesses run with a 12 s kill
  timeout, a 1 s stdout-drain bound, a 4 MiB output cap and no console
  window; child output is never logged.

## Supported versions

Pre-1.0: only the latest release is supported.
