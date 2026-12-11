# Privacy

OmniBar is local-first.

- No OmniBar account, server, analytics, telemetry, crash reporting or ads.
- Secrets (API keys / OAuth tokens you paste) are stored only in the Windows
  Credential Manager via the OS keyring, used only by the Rust backend, and
  never sent to the webview renderer, logs, or error messages.
- Network requests go directly from your machine to the provider endpoints:
  `api.anthropic.com` (Claude usage), `chatgpt.com` (Codex usage),
  `api.kimi.com` (Kimi usages), `daily-cloudcode-pa.googleapis.com`
  (Antigravity quota summary). No other destination receives your credentials.
- Cached snapshots shown as `STALE` after a failed refresh live only in
  process memory for the current run.
- Deleting a provider entry in *Connect accounts* removes its secret from the
  Credential Manager.

Sanitized snapshots (percentages, plan names, balances, reset times) are
still account information — treat screenshots of the panel accordingly.
