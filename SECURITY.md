# Security policy

## Reporting a vulnerability

Please report suspected credential-exposure or auth-bypass issues privately
via GitHub's *Report a vulnerability* (Security advisories) on this
repository. Do not open a public issue with secrets, tokens, or raw provider
responses. Include reproduction steps with synthetic/redacted data only.

## Model

- The Rust backend owns secrets and network calls; the React renderer only
  receives sanitized snapshots (percentages, plans, balances, reset times).
- Secrets are write-only from the UI: `save_secret` stores into the OS
  credential vault; there is intentionally no command that reads a secret
  back into the frontend.
- Provider parsers are defensive: missing/renamed fields fail closed to
  last-known-good or an `UNAVAILABLE` status instead of fabricating numbers,
  and error details never include tokens or response bodies.
- OmniBar does not call Anthropic's token endpoint with Claude Code refresh
  tokens (refresh rotation can invalidate the official client's session);
  Claude support is token-import based until its own login flow is verified.

## Supported versions

Pre-1.0: only the latest release is supported.
