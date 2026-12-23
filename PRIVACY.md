# Privacy

OmniBar is local-first.

- No OmniBar account, server, analytics, telemetry, crash reporting or ads.
- Secrets (API keys / OAuth tokens you paste) are stored only in the Windows
  Credential Manager via the OS keyring, used only by the Rust service, and
  never shown in the UI, written to logs, or included in error messages.
  The app is a single native GPUI process — there is no web renderer.
- Network requests go directly from your machine to the provider endpoints:
  `api.anthropic.com` (Claude usage), `chatgpt.com` (Codex usage),
  `api.kimi.com` (Kimi usages), `daily-cloudcode-pa.googleapis.com`
  (Antigravity quota summary). No other destination receives your credentials.
  The optional app-update check (Settings → Updates, on by default, can be
  turned off) additionally contacts `api.github.com` and GitHub's release
  download host to compare the installed version and, when you choose to
  update, download the official installer. It sends only the app version
  string — no credentials or account data — and never installs anything
  without your action.
- Cached snapshots shown as `STALE` after a failed refresh live only in
  process memory for the current run.
- Deleting a provider entry in *Connect accounts* removes its secret from the
  Credential Manager.

Sanitized snapshots (percentages, plan names, balances, reset times) are
still account information — treat screenshots of the panel accordingly.
