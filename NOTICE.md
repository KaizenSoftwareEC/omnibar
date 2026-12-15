# Notices

## Provider marks

OmniBar displays the official provider logomarks for identification only
(nominative fair use in a quota dashboard). Trademarks belong to their
respective owners; no endorsement is implied.

Provider marks are vendored as SVG in `crates/gpui/assets/providers/`,
normalized to a `24×24` canvas with an 18-unit visible height centered
at `y=12`. Full-color marks (Claude, Codex, Antigravity) are rendered by
GPUI via resvg with authored fills preserved; monochrome marks (Kimi's K
layer + `#1783FF` droplet layer, OpenCode) are rendered via GPUI's
tintable `svg()` alpha mask using the active theme's text token (and
brand blue for Kimi's droplet). Artwork comes from standard icon libraries:

| Provider    | Mark source                                                              | Brand color |
| ----------- | ------------------------------------------------------------------------ | ----------- |
| Claude      | Simple Icons (`claude` slug, CC0 — product starburst mark)               | `#D97757`   |
| Codex       | Official product glyph via LobeHub Icons (gradient, tile removed)        | `#7A9DFF`   |
| Kimi        | Official logomark via LobeHub Icons (transparent K + blue droplet)       | `#1783FF`   |
| Antigravity | Official color app icon via LobeHub Icons (masked Google gradient)       | `#3186FF`   |
| OpenCode    | Official `Mark` glyph (`packages/ui/src/components/logo.tsx`, MIT)       | `currentColor` |

Simple Icons artwork is CC0-1.0. theSVG collection and OpenCode artwork are
distributed under MIT by their respective projects; the underlying
trademarks remain property of Anthropic, OpenAI, Moonshot AI, Google and
Anomaly Innovations respectively.

## UI icons

Monochrome UI icons in `crates/gpui/assets/icons/` are Material Icons
(packaged by MUI as `@mui/icons-material`, `@mui/icons-material@7.3.0`:
Close, Minimize, CropSquare, AccountCircle, Palette, Settings, Check, Widgets), path
data extracted and vendored as SVG. Material Icons are licensed under
the Apache License 2.0 (Google LLC); MUI packages are MIT. GPUI paints
them through its tintable `svg()` element in the active theme's color.

## Backdrop scenes

Animated theme backgrounds run the Gentle Shell scene kit (`assets/kit.js`)
and scene files (`assets/scenes/`), from claude-desktop-themes by
0toshigami (MIT — see `assets/scenes/LICENSE`), executed in an embedded
QuickJS sandbox and painted by the GPUI shell.

## Code license

OmniBar's own code is MIT — see [LICENSE](LICENSE).
