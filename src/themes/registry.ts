/**
 * Central theme registry — the single source of truth for theme ids/labels.
 *
 * To create a theme:
 * 1. Add a `[data-theme="<id>"]` token block in src/themes.css defining EVERY
 *    required token listed at the top of that file.
 * 2. Add one entry here.
 * 3. Run `npm run themes:check` (fails if registry/CSS drift or tokens miss).
 * Components never change: they only consume var(--…) tokens.
 */
// All themes come from Gentle Shell (gentle-shell-gpui/crates/app/themes/*.json).
export const THEMES = [
  { id: "clay", label: "Clay", category: "core" },
  { id: "clay-light", label: "Clay Light", category: "core" },
  { id: "gentle", label: "Gentle", category: "core" },
  { id: "gentleman-cute", label: "Gentleman Cute", category: "core" },
  { id: "gentleman-sexy", label: "Gentleman Sexy", category: "core" },
  { id: "studio", label: "Studio", category: "core" },
  { id: "studio-light", label: "Studio Light", category: "core" },
  { id: "aurora", label: "Aurora", scene: "aurora", sky: ["#0b1a2e", "#070a14", "#05060d"], bg: "#070a14", text: "#eef1f8", accent: "#5cf2b8", category: "animated" },
  { id: "cloud-drift", label: "Cloud Drift", scene: "cloud-drift", sky: ["#4fa3e8", "#86c3f0", "#b6dbf6"], bg: "#d8ecfa", text: "#1d3447", accent: "#2f78bd", category: "animated" },
  { id: "context-rain", label: "Context Rain", scene: "context-rain", sky: ["#030605", "#06100d", "#0a1a14"], bg: "#060b0a", text: "#dff5ea", accent: "#3fe0a0", veil: 0.45, category: "animated" },
  { id: "egdev-pulso", label: "EGDEV Pulso", scene: "egdev-pulso", sky: ["#060103", "#0a0204", "#13070a"], bg: "#141518", text: "#ffffff", accent: "#ff0036", veil: 0.35, category: "animated" },
  { id: "fireflies", label: "Fireflies", scene: "fireflies", sky: ["#070c09", "#0c1710", "#1b3522"], bg: "#0b130e", text: "#e3eedc", accent: "#d8e86a", category: "animated" },
  { id: "heavy-rain-forest", label: "Heavy Rain Forest", scene: "heavy-rain-forest", sky: ["#0e211c", "#1b4138", "#143029", "#081210"], bg: "#0a1513", text: "#e2efe9", accent: "#63d9a8", veil: 0.25, category: "animated" },
  { id: "honu-lagoon", label: "Honu Lagoon", scene: "honu-lagoon", sky: ["#35a6f0", "#1d7ad8", "#1650b2"], bg: "#0f3a44", text: "#e3f6f2", accent: "#5fd0b8", category: "animated" },
  { id: "jellyfish", label: "Jellyfish", scene: "jellyfish", sky: ["#174784", "#0c2b58", "#071a3a"], bg: "#0a1830", text: "#dfe7fb", accent: "#a58cf0", category: "animated" },
  { id: "koi-pond", label: "Koi Pond", scene: "koi-pond", sky: ["#4aa08c", "#2f8070", "#1f6156"], bg: "#11332d", text: "#e4f2ea", accent: "#ef8a4a", category: "animated" },
  { id: "lantern-night", label: "Lantern Night", scene: "lantern-night", sky: ["#070c1c", "#24305e", "#0e1a30", "#08111f", "#050a14"], bg: "#0b1424", text: "#efe6d2", accent: "#f2a541", category: "animated" },
  { id: "moonlit", label: "Moonlit", scene: "moonlit", sky: ["#1a2a5e", "#0d1530", "#090f24"], bg: "#0d1530", text: "#dbe2f5", accent: "#d9c98f", category: "animated" },
  { id: "neon-rain", label: "Neon Rain", scene: "neon-rain", sky: ["#05070f", "#0b1024", "#1e1838", "#34203f"], bg: "#0c1020", text: "#e3e8f6", accent: "#ff5fa2", category: "animated" },
  { id: "panda", label: "Panda", scene: "panda", sky: ["#0b130f", "#11201a", "#1a3324"], bg: "#0f1712", text: "#f4efe2", accent: "#8fca62", veil: 0.35, category: "animated" },
  { id: "petals", label: "Petals", scene: "petals", sky: ["#2a1630", "#160d16", "#0e080e"], bg: "#160d16", text: "#f7edf2", accent: "#f4a6c6", category: "animated" },
  { id: "rosefall-pink", label: "Rosefall Pink", scene: "rosefall", sky: ["#281622", "#190f18", "#100b12"], bg: "#1a101a", text: "#f7eaf0", accent: "#f4a1b5", veil: 0.34, category: "animated" },
  { id: "rosefall", label: "Rosefall", scene: "rosefall", sky: ["#160c13", "#0e090e", "#09070b"], bg: "#1a101a", text: "#f7eaf0", accent: "#ee6576", veil: 0.34, category: "animated" },
  { id: "sakura-dusk", label: "Sakura Dusk", scene: "sakura-dusk", sky: ["#17112b", "#2a1c44", "#523058", "#8c4a5e"], bg: "#231a2e", text: "#f6e9f0", accent: "#f29bb8", category: "animated" },
  { id: "snow-cabin", label: "Snow Cabin", scene: "snow-cabin", sky: ["#060b18", "#101c38", "#1c2a4a"], bg: "#0e1628", text: "#e6edf8", accent: "#ffb85c", category: "animated" },
  { id: "star-voyage", label: "Star Voyage", scene: "star-voyage", sky: ["#2a1a52", "#120d2e", "#08061a"], bg: "#0d0a1f", text: "#e6ecff", accent: "#ff6fb5", category: "animated" },
  { id: "tube-amp", label: "Tube Amp", scene: "tube-amp", sky: ["#0b0605", "#150c09", "#24130b"], bg: "#140c09", text: "#f3e6d6", accent: "#ff9a3c", veil: 0.3, category: "animated" },
  { id: "oled-black", label: "OLED Black", category: "popular" },
  { id: "dracula", label: "Dracula", category: "popular" },
  { id: "nord", label: "Nord", category: "popular" },
  { id: "tokyo-night", label: "Tokyo Night", category: "popular" },
  { id: "catppuccin-mocha", label: "Catppuccin Mocha", category: "popular" },
  { id: "catppuccin-macchiato", label: "Catppuccin Macchiato", category: "popular" },
  { id: "gruvbox-dark", label: "Gruvbox Dark", category: "popular" },
  { id: "one-dark", label: "One Dark", category: "popular" },
  { id: "solarized-dark", label: "Solarized Dark", category: "popular" },
  { id: "ros-pine", label: "Ros\u00e9 Pine", category: "popular" },
  { id: "kanagawa", label: "Kanagawa", category: "popular" },
  { id: "everforest", label: "Everforest", category: "popular" },
  { id: "monokai", label: "Monokai", category: "popular" },
  { id: "ayu-dark", label: "Ayu Dark", category: "popular" },
  { id: "night-owl", label: "Night Owl", category: "popular" },
  { id: "github-dark", label: "GitHub Dark", category: "popular" },
  { id: "material", label: "Material", category: "popular" },
  { id: "synthwave-84", label: "Synthwave '84", category: "popular" },
  { id: "github-light", label: "GitHub Light", category: "popular" },
  { id: "catppuccin-latte", label: "Catppuccin Latte", category: "popular" },
] as const;

export type ThemeId = (typeof THEMES)[number]["id"];

export function isThemeId(v: string): v is ThemeId {
  return THEMES.some((t) => t.id === v);
}
