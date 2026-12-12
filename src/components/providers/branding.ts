import type { ProviderId } from "../../api";

/**
 * Central provider branding: official mark + standard brand color per provider.
 * Sources are pinned standard icon libraries (see NOTICE.md):
 * - Anthropic: Simple Icons (anthropic slug), recolored to brand clay #D97757
 * - OpenAI: official blossom mark (theSVG mirror of OpenAI assets), brand green
 * - Kimi: official logomark from the Kimi brand assets (black tile, blue drop)
 * - Antigravity: official color app icon artwork (theSVG mirror), primary #3186FF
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
    source:
      "https://cdn.jsdelivr.net/gh/glincker/thesvg@main/public/icons/antigravity-google/color.svg",
    mono: false,
  },
  claude: {
    color: "#D97757",
    source: "https://cdn.simpleicons.org/anthropic/D97757",
    mono: true,
  },
  codex: {
    color: "#10A37F",
    source:
      "https://cdn.jsdelivr.net/gh/glincker/thesvg@main/public/icons/openai/default.svg",
    mono: true,
  },
  kimi: {
    color: "#027AFF",
    source: "https://cdn.jsdelivr.net/gh/glincker/thesvg@main/public/icons/kimi/default.svg",
    mono: false,
  },
};
