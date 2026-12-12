import type { ProviderId } from "../../api";

/**
 * Central provider branding: official mark + standard brand color per provider.
 * Sources are pinned standard icon libraries (see NOTICE.md):
 * - Claude: Simple Icons (claude slug — the product starburst, not the
 *   Anthropic company "A" mark), brand clay #D97757
 * - Codex: official product glyph via LobeHub icons (violet→blue gradient
 *   blossom with white >_ prompt; white squircle tile removed, glyph only)
 *   — not the OpenAI knot
 * - Kimi: official logomark from the Kimi brand assets via LobeHub icons
 *   (transparent K glyph + signature blue droplet; no black tile)
 * - Antigravity: official color app icon via LobeHub icons (masked Google
 *   gradient clipped to the swoosh), primary #3186FF
 * `mono` marks single-path marks that should tint with `color`;
 * multicolor marks keep their own fills untouched.
 */
export interface ProviderBrand {
  /** Standard brand accent color (hex, from the provider's brand palette). */
  color: string;
  /** Canonical source URL of the SVG artwork. */
  source: string;
  mono: boolean;
}

export const PROVIDER_BRANDS: Record<ProviderId, ProviderBrand> = {
  antigravity: {
    color: "#3186FF",
    source: "https://unpkg.com/@lobehub/icons-static-svg@latest/icons/antigravity-color.svg",
    mono: false,
  },
  claude: {
    color: "#D97757",
    source: "https://cdn.simpleicons.org/claude",
    mono: true,
  },
  codex: {
    // Mid-point of the official gradient #B1A7FF → #3941FF.
    color: "#7A9DFF",
    source: "https://unpkg.com/@lobehub/icons-static-svg@latest/icons/codex-color.svg",
    mono: false,
  },
  kimi: {
    color: "#1783FF",
    source: "https://unpkg.com/@lobehub/icons-static-svg@latest/icons/kimi-color.svg",
    mono: true,
  },
};
