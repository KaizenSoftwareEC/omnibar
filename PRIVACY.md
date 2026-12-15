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
- Optional local OpenCode provider (`ProviderKind::Local`): only when you
  add it yourself (Settings → Accounts → Add → Local), OmniBar reads
  OpenCode's local SQLite database **read-only** on your machine (directly
  on Windows, or inside a WSL distro that is already running — a stopped
  distro is never started; environment discovery runs only when you press
  *Detect*). Queries are strictly filtered to OpenCode's own provider lane
  and return only aggregate token/cost counts, prompt counts, and
  rate-limit error timestamps — never chat text, titles, or message
  content. OmniBar never exports or reads OpenCode credentials
  (`auth.json` is never opened and the OS credential vault is never
  touched for OpenCode) and never calls third-party provider APIs with
  OpenCode's keys; if you are signed in to OpenCode Console inside
  OpenCode, the optional limits lookup is performed by your local OpenCode
  CLI talking to OpenCode's service. Removing the local account in
  *Connect accounts* deletes its local configuration; the OpenCode
  database itself is never modified.
- Cached snapshots shown as `STALE` after a failed refresh live only in
  process memory for the current run.
- Deleting a provider entry in *Connect accounts* removes its secret from the
  Credential Manager.

Sanitized snapshots (percentages, plan names, balances, reset times) are
still account information — treat screenshots of the panel accordingly.
