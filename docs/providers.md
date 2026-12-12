# Providers

OmniBar connects to four AI providers. Cards and rows are always alphabetical
(Antigravity, Claude, Codex, Kimi). Only providers you have connected appear
in the panel and widget; connect them in Settings → Proveedores.

| Provider | Quota windows | Balances | Connection options |
|---|---|---|---|
| Antigravity | quota groups/buckets | — | Official Google OAuth (loopback, port 51121) or paste token |
| Claude | usage windows (limits) | extra-usage credits when reported | Official OAuth (manual code paste) or paste token |
| Codex | wham usage windows | credit balance when reported | Official OAuth (loopback, port 1455) or paste token |
| Kimi | 7-day + 5-hour windows | total quota | Device-code sign-in or paste API key |

## How data is fetched

- All requests are made by the Rust backend to each provider's official API
  with the stored credential (never from the UI).
- Antigravity uses the `daily-cloudcode-pa.googleapis.com` host — the
  unprefixed host returns dummy fractions.
- On 401/403 the backend refreshes the OAuth token once (rotated refresh
  tokens are persisted) and retries; transient failures show last-known-good
  stale data.
- Parsers are pure `serde_json::Value -> ProviderSnapshot` functions in
  `crates/omnibar-core/src/providers.rs` with fixture tests — endpoints are
  undocumented and drift, so fixtures pin the fields we read.

## Credentials

- Pasted keys/tokens and OAuth token sets are stored **only** in the Windows
  Credential Manager (via the `keyring` crate), keyed per provider.
- The frontend can save/clear a secret (`save_secret` / `delete_secret`) but
  can never read one back.
- OmniBar does not require any provider CLI to be installed and does not scan
  local session logs; if a provider's official API is unavailable, the card
  shows its status honestly instead of fake data.

## Adding a provider (contributors)

1. Add the parser + fixtures in `crates/omnibar-core` (pure, no network).
2. Wire the fetch/refresh path in `crates/omnibar-service/src/pipeline.rs`.
3. Add the brand mark PNG to `crates/omnibar-gpui/assets/` (rasterized from
   the standard SVG) and credit the mark in NOTICE.md (see TRADEMARKS.md).
4. Keep alphabetical order and `node scripts/check-locales.mjs` green.
