# Providers

OmniBar supports four AI providers, each over its own cloud API:
Antigravity, Claude, Codex and Kimi. Cards and rows are always
alphabetical (Antigravity, Claude, Codex, Kimi). Only providers you have
connected appear in the panel and widget; connect them in
Settings → Providers.

| Provider    | Quota windows                 | Balances                         | Connection options |
| ----------- | ----------------------------- | -------------------------------- | ------------------ |
| Antigravity | quota groups/buckets          | —                                | Official Google OAuth (loopback, port 51121) or paste token |
| Claude      | usage windows (limits)        | extra-usage credits when reported | Official OAuth (manual code paste) or paste token |
| Codex       | wham usage windows            | credit balance when reported     | Official OAuth (loopback, port 1455) or paste token |
| Kimi        | 7-day + 5-hour windows        | total quota                      | Device-code sign-in or paste API key |

## How data is fetched

- All requests are made by the Rust backend to each provider's official
  API with the stored credential (never from the UI).
- Antigravity uses the `daily-cloudcode-pa.googleapis.com` host — the
  unprefixed host returns dummy fractions.
- On 401/403 the backend refreshes the OAuth token once when a refresh
  token is stored (rotated refresh tokens are persisted) and retries.
  Transient failures show last-known-good stale data.
- Parsers are pure `serde_json::Value -> ProviderSnapshot` functions in
  `crates/core/src/providers/` with fixture tests — endpoints are
  undocumented and drift, so fixtures pin the fields we read.

## Credentials

- Pasted keys/tokens and OAuth token sets are stored **only** in the Windows
  Credential Manager (via the `keyring` crate), keyed per provider.
- The frontend can save/clear a secret (`save_secret` / `delete_secret`) but
  can never read one back.
- No provider CLI is required, and OmniBar never scans local session logs;
  if a provider's official API is unavailable, the card shows its status
  honestly instead of fake data.

## Adding a provider (contributors)

1. Add the parser + fixtures in `crates/core` (pure, no network).
2. Wire the fetch/refresh path in `crates/service/src/pipeline.rs`.
3. Add the brand mark SVG to `crates/gpui/assets/providers/` and credit the
   mark in `NOTICE.md` (see TRADEMARKS.md). Normalize every mark to an
   explicit `width="24" height="24" viewBox="0 0 24 24"` with an 18-unit
   visible height centered at `y=12` (split monochrome marks into layers
   when a brand accent dot must keep its color) and wire it in
   `panel.rs::provider_icon` (multi-color via cached `img()`, monochrome
   via theme-tinted `svg().data()`).
4. Keep alphabetical order and `node scripts/check-locales.mjs` green.
