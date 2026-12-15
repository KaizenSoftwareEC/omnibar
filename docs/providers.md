# Providers

OmniBar supports five AI providers in two kinds: **Remote** (OmniBar signs
in directly against the provider's cloud API) and **Local** (credentials
imported on demand from an AI coding tool on your PC or WSL). Cards and rows
are always alphabetical (Antigravity, Claude, Codex, Kimi, OpenCode). Only
providers you have connected appear in the panel and widget; connect them
in Settings → Providers.

| Provider    | Kind   | Quota windows                 | Balances                         | Connection options |
| ----------- | ------ | ----------------------------- | -------------------------------- | ------------------ |
| Antigravity | Remote | quota groups/buckets          | —                                | Official Google OAuth (loopback, port 51121) or paste token |
| Claude      | Remote | usage windows (limits)        | extra-usage credits when reported | Official OAuth (manual code paste) or paste token |
| Codex       | Remote | wham usage windows            | credit balance when reported     | Official OAuth (loopback, port 1455) or paste token |
| Kimi        | Remote | 7-day + 5-hour windows        | total quota                      | Device-code sign-in or paste API key |
| OpenCode    | Local  | OpenCode Go meters (5h / weekly / monthly) and Console budgets, when signed in to OpenCode Console | Console budget left + local tokens (today / 7 days) and cost (7 days) | Pure local read from Windows or WSL — no keys imported |

## Local connectors: OpenCode (Windows + WSL)

- In Settings → Providers → Add → **Local → OpenCode**, click **Detect
  OpenCode**. Detection runs only on that click and lists the OpenCode
  installations found on Windows and in each WSL distro. Click **Add** on
  an environment to show it in the panel and widget.
- **Pure local reader — no keys imported:** OmniBar never calls
  `opencode auth export`, never reads `auth.json`, never stores OpenCode
  secrets in the Windows Credential Manager, and never calls Kimi/Claude/
  Codex APIs with OpenCode's credentials.
- **OpenCode Go / Console limits:** read locally via `opencode api GET
  /api/experimental/usage/limits`. This returns OpenCode Go's `rolling`
  (5-hour), `weekly` (7-day) and `monthly` meters plus Console budgets in
  USD **only when you are signed in to OpenCode Console inside OpenCode**.
- **OpenCode Free Monitor (no sign-in required, 100% filtered to OpenCode's
  own lane):** third-party models used inside OpenCode (Kimi, Claude,
  Codex, DeepSeek, …) are never mixed into these numbers:
  1. *Observed consumption (verified):* token usage via `opencode stats
     --json` filtered to `providerID == "opencode"` (**Free models ·
     tokens** today / 7 days; when signed in to Console, OpenCode-lane
     tokens and cost). Prompt counts today / 7 days are counted from
     `opencode.db` opened **strictly read-only** (`SQLITE_OPEN_READ_ONLY`
     + `PRAGMA query_only = ON`), counting each user prompt whose first
     assistant reply used `providerID == "opencode"` — only an integer
     count is read, never prompt or message text.
  2. *Server status (verified):* the same read-only query (with a local
     HTTP API fallback when the database is unavailable) checks for an
     HTTP `429` (`provider.free-limit` / `FreeUsageLimitError`) on
     `providerID == "opencode"` and its `retryAfterMs` — working even when
     the OpenCode server is stopped. While that deadline is in the future,
     the card shows `RateLimited` with the exact local reset time (*Podrás
     usarlo de nuevo a las HH:MM*); otherwise no free-limit block is active.
  3. *Remaining quota (unknown):* shown explicitly as *«OpenCode no muestra
     cuánto queda»* / *«OpenCode does not show how much is left»* while
     OpenCode Zen does not publish the free-lane counter. OmniBar never
     fabricates remaining free quota or third-party percentages.
- **WSL power behavior:** background refreshes only query WSL distros that
  are already running (`wsl.exe -l --running -q`); a stopped WSL VM is
  never woken up just to read stats (the card shows its stopped/stale
  state until WSL is running). OmniBar never edits OpenCode's database or
  files, and never scans session logs.

## How data is fetched

- All requests are made by the Rust backend to each provider's official API
  with the stored credential (never from the UI). OpenCode accounts query
  their mapped upstream provider's quota endpoint using the imported key.
- Antigravity uses the `daily-cloudcode-pa.googleapis.com` host — the
  unprefixed host returns dummy fractions.
- On 401/403 the backend refreshes the OAuth token once for Remote
  providers (rotated refresh tokens are persisted) and retries. Local
  OpenCode accounts read only OpenCode's own local usage endpoints and
  stats. Transient failures show last-known-good stale data.
- Parsers are pure `serde_json::Value -> ProviderSnapshot` functions in
  `crates/core/src/providers/` with fixture tests — endpoints are
  undocumented and drift, so fixtures pin the fields we read.

## Credentials

- Pasted keys/tokens and OAuth token sets are stored **only** in the Windows
  Credential Manager (via the `keyring` crate), keyed per provider.
- The frontend can save/clear a secret (`save_secret` / `delete_secret`) but
  can never read one back. Local OpenCode accounts store no secrets at all
  (only the environment id, e.g. `wsl:Ubuntu`, in `settings.json`).
- No provider CLI is required for Remote providers, and OmniBar never scans
  local session logs; if a provider's official API is unavailable, the card
  shows its status honestly instead of fake data.

## Adding a provider (contributors)

1. Add the parser + fixtures in `crates/core` (pure, no network).
2. Wire the fetch/refresh path in `crates/service/src/pipeline.rs` (and the
   connector in `crates/core/src/connectors/` + `crates/service/src/connectors/`
   for a Local provider).
3. Add the brand mark SVG to `crates/gpui/assets/providers/` and credit the
   mark in `NOTICE.md` (see TRADEMARKS.md). Normalize every mark to an
   explicit `width="24" height="24" viewBox="0 0 24 24"` with an 18-unit
   visible height centered at `y=12` (split monochrome marks into layers
   when a brand accent dot must keep its color) and wire it in
   `panel.rs::provider_icon` (multi-color via cached `img()`, monochrome
   via theme-tinted `svg().data()`).
4. Keep alphabetical order and `node scripts/check-locales.mjs` green.
