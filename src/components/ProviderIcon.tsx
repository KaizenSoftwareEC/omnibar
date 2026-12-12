import { PROVIDER_NAMES, type ProviderId } from "../api";
import { PROVIDER_BRANDS } from "./providers/branding";
import anthropicSvg from "../assets/providers/anthropic.svg?raw";
import openaiSvg from "../assets/providers/openai.svg?raw";
import kimiSvg from "../assets/providers/kimi.svg?raw";
import antigravitySvg from "../assets/providers/antigravity.svg?raw";
import "./ProviderIcon.css";

// Local vendored copies of the standard provider marks (see NOTICE.md).
// Trusted static assets only — never user-provided SVG.
const RAW_SVG: Record<ProviderId, string> = {
  antigravity: antigravitySvg,
  claude: anthropicSvg,
  codex: openaiSvg,
  kimi: kimiSvg,
};

/** Official provider mark, colored with the standard brand color. */
export function ProviderIcon({
  provider,
  size = 18,
  className = "",
}: {
  provider: ProviderId;
  size?: number;
  className?: string;
}) {
  const brand = PROVIDER_BRANDS[provider];
  return (
    <span
      className={`provider-icon${brand.mono ? " mono" : ""} ${className}`.trim()}
      style={{ width: size, height: size, color: brand.color }}
      role="img"
      aria-label={PROVIDER_NAMES[provider]}
      title={PROVIDER_NAMES[provider]}
      dangerouslySetInnerHTML={{ __html: RAW_SVG[provider] }}
    />
  );
}
