import type { ProviderId } from "../../api";

/**
 * Central provider branding: official mark + standard brand color per provider.
 * Sources are pinned standard icon libraries (see NOTICE.md):
 * - Claude: Simple Icons (claude slug — the product starburst, not the
 *   Anthropic company "A" mark), brand clay #D97757
 * - OpenAI: official blossom mark (theSVG mirror of OpenAI assets), brand green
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
    color: "#10A37F",
    source:
      "https://cdn.jsdelivr.net/gh/glincker/thesvg@main/public/icons/openai/default.svg",
    mono: true,
  },
  kimi: {
    color: "#1783FF",
    source: "https://unpkg.com/@lobehub/icons-static-svg@latest/icons/kimi-color.svg",
    mono: true,
  },
};
