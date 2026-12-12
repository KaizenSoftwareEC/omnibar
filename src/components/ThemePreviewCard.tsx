import type { ThemeId } from "../themes/registry";
import "./ThemePreviewCard.css";

/**
 * Equal preview card for one theme: the card itself carries
 * data-theme={id}, so every token inside resolves from that theme's block
 * in themes.css — a truthful mini rendering (colors, radius, bar shape,
 * fonts) before applying it. Clicking selects the theme.
 */
export function ThemePreviewCard({
  id,
  label,
  active,
  onSelect,
  sky,
  scene,
}: {
  id: ThemeId;
  label: string;
  active: boolean;
  onSelect: (id: ThemeId) => void;
  sky?: readonly string[];
  scene?: string;
}) {
  return (
    <button
      type="button"
      className="theme-preview"
      data-theme={id}
      aria-pressed={active}
      onClick={() => onSelect(id)}
      style={
        sky && sky.length > 0
          ? { backgroundImage: `linear-gradient(180deg, ${sky.join(", ")})` }
          : undefined
      }
    >
      <span className="tp-head">
        <span className="tp-dot" />
        <span className="tp-dot" />
        <span className="tp-dot" />
        {active && <span className="tp-check">✓</span>}
      </span>
      <span className="tp-sample">Aa BbCcMm 123</span>
      <span className="tp-bar">
        <span className="tp-bar-fill" />
      </span>
      <span className="tp-swatches">
        <i className="tp-swatch sw-accent" />
        <i className="tp-swatch sw-accent2" />
        <i className="tp-swatch sw-ok" />
        <i className="tp-swatch sw-warn" />
        <i className="tp-swatch sw-critical" />
      </span>
      <span className="tp-name">{label}</span>
      {scene && <span className="tp-scene">{scene}</span>}
    </button>
  );
}
