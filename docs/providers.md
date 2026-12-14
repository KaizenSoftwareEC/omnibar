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
| OpenCode    | Local  | windows of each supported integration inside OpenCode | — | On-demand Detect → Import from Windows or WSL |

## Local connectors: OpenCode (Windows + WSL)

- In Settings → Providers → Add → **Local → OpenCode**, click **Detect
  OpenCode**. Detection runs only on that click (never in the background)
  and lists the integrations configured in OpenCode on Windows and in each
  WSL distro, without exposing secrets to the UI.
- Supported OpenCode integrations: `anthropic` (Claude), `openai` /
  `openai-codex` (Codex), `kimi-code-plan-global` / `kimi-code-plan` /
  `kimi-code` / `kimi` (Kimi, with `.ai` vs `.com` endpoints inferred from
  the plan id), and `google` with OAuth (Antigravity). Other integrations
  (e.g. `meta`, GitHub Copilot, custom endpoints, plain Gemini API keys)
  are shown as *Not supported yet* and cannot be imported.
- Click **Import** on a connection (or **Import all supported**). OmniBar
  stores the credential in the Windows Credential Manager as an OpenCode
  account. Clicking **Renew** on an already-imported connection refreshes
  its stored credential in place instead of creating a duplicate.
- **OpenCode v2+** is read through `opencode auth list --format json` and
  `opencode auth export <id>` (looked up on `PATH` and in
  `~/.opencode/bin`). Legacy **OpenCode v1** `auth.json` is used only when
  the v2 CLI is not installed. OmniBar never edits OpenCode's database or
  files, and never scans session logs.

## How data is fetched

- All requests are made by the Rust backend to each provider's official API
  with the stored credential (never from the UI). OpenCode accounts query
  their mapped upstream provider's quota endpoint using the imported key.
- Antigravity uses the `daily-cloudcode-pa.googleapis.com` host — the
  unprefixed host returns dummy fractions.
- On 401/403 the backend refreshes the OAuth token once for Remote
  providers (rotated refresh tokens are persisted) and retries. Local
  OpenCode imports never rotate shared OAuth refresh tokens in place (that
  could invalidate OpenCode's own session): OAuth imports keep only the
  access token and expiry, so when one expires, renew it with an explicit
  re-import. Transient failures show last-known-good stale data.
- Parsers are pure `serde_json::Value -> ProviderSnapshot` functions in
  `crates/core/src/providers/` with fixture tests — endpoints are
  undocumented and drift, so fixtures pin the fields we read.

## Credentials

- Pasted keys/tokens and OAuth token sets are stored **only** in the Windows
  Credential Manager (via the `keyring` crate), keyed per provider.
- The frontend can save/clear a secret (`save_secret` / `delete_secret`) but
  can never read one back. Local imports pass identifiers only; the service
  re-reads the secret from the tool itself.
- No provider CLI is required for Remote providers, and OmniBar never scans
  local session logs; if a provider's official API is unavailable, the card
  shows its status honestly instead of fake data.

## Adding a provider (contributors)

1. Add the parser + fixtures in `crates/core` (pure, no network).
2. Wire the fetch/refresh path in `crates/service/src/pipeline.rs` (and the
   connector in `crates/core/src/connectors/` + `crates/service/src/connectors/`
   for a Local provider).
3. Add the brand mark SVG to `crates/gpui/assets/providers/` and credit the
   mark in `NOTICE.md` (see TRADEMARKS.md).
4. Keep alphabetical order and `node scripts/check-locales.mjs` green.
