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
- Local connectors (`ProviderKind::Local`, starting with OpenCode) run only
  on an explicit Detect/Import click in Settings — never on background
  refresh, so importing never wakes the WSL VM periodically. Discovery
  invokes `opencode auth list --format json` (metadata only) and
  `opencode auth export <id>` inside `service` with a 12 s kill timeout, a
  1 s stdout-drain bound, a 4 MiB output cap and no console window; child
  output is never logged. The UI sends identifiers only and `service`
  re-reads the selected credential itself before writing it to the OS
  vault. Imported OAuth credentials keep only the access token and expiry
  (never the shared refresh token), so OmniBar cannot rotate a token out
  from under OpenCode; expired OAuth imports are renewed by an explicit
  re-import. Legacy v1 `auth.json` is read only when the v2 CLI is absent.

## Supported versions

Pre-1.0: only the latest release is supported.
