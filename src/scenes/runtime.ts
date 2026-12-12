/**
 * Web runtime for Gentle Shell background scenes (gentle-shell-gpui
 * crates/app/src/shared/backdrop/kit.js, MIT). Reimplements the same
 * globals/helpers/semantics on Canvas2D so the vendored scene files in
 * ./files run unchanged: SCENES registry, hash/noise/fbm math, path
 * builder, glyph/drift/twinkle ASCII helpers, and the cell/sprite engine.
 */

export interface SceneThemeColors {
  bg: string;
  text: string;
  muted: string;
  accent: string;
  info: string;
  success: string;
  warning: string;
  danger: string;
  light: string;
}

type AnyFn = (...args: any[]) => any;

export interface SceneDef {
  draw?: (g: any, t: number) => void;
  cell?: (x: number, y: number, cols: number, rows: number, t: number) => any;
  sprites?: (cols: number, rows: number, t: number) => any[];
  size?: number;
}

export const SCENES: Record<string, SceneDef> = {};

// ── Color parsing (mirrors kit __color) ─────────────────────────────────────
function parseColor(c: unknown): [number, number, number, number] {
  if (typeof c === "number") return [(c >> 16) & 255, (c >> 8) & 255, c & 255, 1];
  const s = String(c).trim();
  if (s[0] === "#") {
    let h = s.slice(1);
    if (h.length === 3 || h.length === 4) h = [...h].map((x) => x + x).join("");
    const rgb = parseInt(h.slice(0, 6), 16) || 0;
    const a = h.length === 8 ? parseInt(h.slice(6, 8), 16) / 255 : 1;
    return [(rgb >> 16) & 255, (rgb >> 8) & 255, rgb & 255, a];
  }
  const m = /rgba?\(([^)]*)\)/i.exec(s);
  if (m) {
    const p = m[1].split(/[\s,/]+/).filter(Boolean).map(Number);
    return [p[0] & 255, p[1] & 255, p[2] & 255, p.length > 3 ? p[3] : 1];
  }
  return [255, 255, 255, 1];
}

function cssColor(c: unknown, alphaMul = 1): string {
  const [r, g, b, a] = parseColor(c);
  const a2 = Math.min(1, Math.max(0, alphaMul * a));
  return `rgba(${r},${g},${b},${a2})`;
}

// ── Path builder ─────────────────────────────────────────────────────────────
let currentGfx: SceneGraphics | null = null;

type PathOp = [number, ...number[]];

function tracePath(ctx: CanvasRenderingContext2D, ops: PathOp[]) {
  ctx.beginPath();
  for (const op of ops) {
    switch (op[0]) {
      case 0: ctx.moveTo(op[1], op[2]); break;
      case 1: ctx.lineTo(op[1], op[2]); break;
      case 2: ctx.quadraticCurveTo(op[3], op[4], op[5], op[6]); break;
      case 3: ctx.bezierCurveTo(op[3], op[4], op[5], op[6], op[7], op[8]); break;
      case 4: ctx.arc(op[1], op[2], op[3], op[4], op[5]); break;
      case 5: ctx.ellipse(op[1], op[2], op[3], op[4], 0, 0, Math.PI * 2); break;
      case 6: ctx.closePath(); break;
    }
  }
}

function pathBounds(ops: PathOp[]): [number, number, number, number] {
  let x0 = Infinity, y0 = Infinity, x1 = -Infinity, y1 = -Infinity;
  const put = (x: number, y: number) => {
    x0 = Math.min(x0, x); y0 = Math.min(y0, y); x1 = Math.max(x1, x); y1 = Math.max(y1, y);
  };
  for (const op of ops) {
    if (op[0] === 4) { put(op[1] - op[3], op[2] - op[3]); put(op[1] + op[3], op[2] + op[3]); }
    else if (op[0] === 5) { put(op[1] - op[3], op[2] - op[4]); put(op[1] + op[3], op[2] + op[4]); }
    else for (let i = 1; i + 1 < op.length; i += 2) put(op[i], op[i + 1]);
  }
  if (!isFinite(x0)) return [0, 0, 0, 0];
  return [x0, y0, x1, y1];
}

class PathBuilder {
  ops: PathOp[] = [];
  open = false;
  x = 0;
  y = 0;
  moveTo(x: number, y: number) { this.ops.push([0, x, y]); this.open = true; this.x = x; this.y = y; return this; }
  lineTo(x: number, y: number) {
    if (!this.open) return this.moveTo(x, y);
    this.ops.push([1, x, y]); this.x = x; this.y = y; return this;
  }
  quadTo(cx: number, cy: number, x: number, y: number) {
    if (!this.open) this.moveTo(this.x, this.y);
    this.ops.push([2, this.x, this.y, cx, cy, x, y]); this.x = x; this.y = y; return this;
  }
  curveTo(c1x: number, c1y: number, c2x: number, c2y: number, x: number, y: number) {
    if (!this.open) this.moveTo(this.x, this.y);
    this.ops.push([3, this.x, this.y, c1x, c1y, c2x, c2y, x, y]); this.x = x; this.y = y; return this;
  }
  arc(cx: number, cy: number, r: number, from: number, to: number) {
    const x = cx + Math.cos(from) * r, y = cy + Math.sin(from) * r;
    if (this.open) this.lineTo(x, y); else this.moveTo(x, y);
    this.ops.push([4, cx, cy, r, from, to]);
    this.x = cx + Math.cos(to) * r; this.y = cy + Math.sin(to) * r;
    return this;
  }
  ellipse(cx: number, cy: number, rx: number, ry: number) {
    this.ops.push([5, cx, cy, rx, ry]); this.open = false; this.x = cx + rx; this.y = cy; return this;
  }
  rect(x: number, y: number, w: number, h: number) {
    this.moveTo(x, y).lineTo(x + w, y).lineTo(x + w, y + h).lineTo(x, y + h).close();
    this.x = x; this.y = y; return this;
  }
  close() { if (this.open) { this.ops.push([6]); this.open = false; } return this; }
  fill(color: unknown, alpha = 1) {
    const gfx = currentGfx;
    if (gfx) {
      const ctx = gfx.ctx;
      ctx.save();
      tracePath(ctx, this.ops);
      ctx.fillStyle = cssColor(color, alpha);
      ctx.fill();
      ctx.restore();
    }
    return this;
  }
  stroke(color: unknown, alpha = 1, width = 1) {
    const gfx = currentGfx;
    if (gfx) {
      const ctx = gfx.ctx;
      ctx.save();
      tracePath(ctx, this.ops);
      ctx.strokeStyle = cssColor(color, alpha);
      ctx.lineWidth = Math.max(0.5, width);
      ctx.stroke();
      ctx.restore();
    }
    return this;
  }
  fillGradient(angle: number, from: unknown, to: unknown, alpha = 1) {
    const gfx = currentGfx;
    if (gfx) {
      const ctx = gfx.ctx;
      const [x0, y0, x1, y1] = pathBounds(this.ops);
      ctx.save();
      tracePath(ctx, this.ops);
      ctx.fillStyle = linearGradient(ctx, x0, y0, x1 - x0, y1 - y0, angle, from, to, alpha);
      ctx.fill();
      ctx.restore();
    }
    return this;
  }
}

function linearGradient(
  ctx: CanvasRenderingContext2D, x: number, y: number, w: number, h: number,
  angle: number, from: unknown, to: unknown, alpha: number,
): CanvasGradient {
  const rad = (angle * Math.PI) / 180;
  const dx = Math.sin(rad), dy = -Math.cos(rad);
  const cx = x + w / 2, cy = y + h / 2;
  const ext = (Math.abs(w * dx) + Math.abs(h * dy)) / 2;
  const grad = ctx.createLinearGradient(cx - dx * ext, cy - dy * ext, cx + dx * ext, cy + dy * ext);
  grad.addColorStop(0, cssColor(from, alpha));
  grad.addColorStop(1, cssColor(to, alpha));
  return grad;
}

// ── Graphics API given to draw(g, t) ─────────────────────────────────────────
export class SceneGraphics {
  width = 0;
  height = 0;
  t = 0;
  image: { x: number; y: number; w: number; h: number } | null = null;
  app = { context: null as number | null, tokens: null as number | null, window: null as number | null, compacting: false, compactions: 0 };
  baseScale = 1;
  constructor(
    public ctx: CanvasRenderingContext2D,
    public theme: SceneThemeColors,
  ) {}
  fromImage(u: number, v: number): [number, number] {
    const m = this.image;
    return m ? [m.x + u * m.w, m.y + v * m.h] : [u * this.width, v * this.height];
  }
  resetTransform() {
    this.ctx.setTransform(this.baseScale, 0, 0, this.baseScale, 0, 0);
  }
  save() { this.ctx.save(); }
  restore() { this.ctx.restore(); }
  translate(x: number, y: number) { this.ctx.translate(x, y); }
  scale(sx: number, sy = sx) { this.ctx.scale(sx, sy); }
  rotate(angle: number) { this.ctx.rotate(angle); }
  rect(x: number, y: number, w: number, h: number, color: unknown, alpha = 1, radius = 0) {
    const ctx = this.ctx;
    ctx.save();
    ctx.fillStyle = cssColor(color, alpha);
    ctx.beginPath();
    if (radius > 0 && typeof ctx.roundRect === "function") ctx.roundRect(x, y, w, h, radius);
    else ctx.rect(x, y, w, h);
    ctx.fill();
    ctx.restore();
  }
  circle(x: number, y: number, r: number, color: unknown, alpha = 1) {
    this.ellipse(x, y, r, r, color, alpha);
  }
  ellipse(x: number, y: number, rx: number, ry: number, color: unknown, alpha = 1) {
    const ctx = this.ctx;
    ctx.save();
    ctx.fillStyle = cssColor(color, alpha);
    ctx.beginPath();
    ctx.ellipse(x, y, Math.abs(rx), Math.abs(ry), 0, 0, Math.PI * 2);
    ctx.fill();
    ctx.restore();
  }
  text(x: number, y: number, text: unknown, color: unknown, alpha = 1, size = 13, bold = false) {
    const ctx = this.ctx;
    const s = String(text);
    const step = size * 0.6;
    let cx = x - (step * ([...s].length - 1)) / 2;
    ctx.save();
    ctx.font = `${bold ? "700 " : ""}${size}px monospace`;
    ctx.textAlign = "center";
    ctx.textBaseline = "middle";
    ctx.fillStyle = cssColor(color, alpha);
    for (const ch of s) {
      if (ch !== " ") ctx.fillText(ch, cx, y);
      cx += step;
    }
    ctx.restore();
  }
  pixels(art: any, x: number, y: number, size = 4, alpha = 1, flip = false) {
    x = Math.round(x); y = Math.round(y); size = Math.max(1, Math.round(size));
    for (const run of art.runs) {
      const [row, col, len, color] = run;
      const c = flip ? art.w - col - len : col;
      this.rect(x + c * size, y + row * size, len * size, size, color, alpha);
    }
  }
  glow(x: number, y: number, r: number, color: unknown, alpha = 1) {
    const ctx = this.ctx;
    const [cr, cg, cb] = parseColor(color);
    const a = Math.min(1, Math.max(0, alpha * parseColor(color)[3]));
    ctx.save();
    const grad = ctx.createRadialGradient(x, y, 0, x, y, Math.max(0.1, r));
    grad.addColorStop(0, `rgba(${cr},${cg},${cb},${a})`);
    grad.addColorStop(1, `rgba(${cr},${cg},${cb},0)`);
    ctx.fillStyle = grad;
    ctx.beginPath();
    ctx.arc(x, y, Math.max(0.1, r), 0, Math.PI * 2);
    ctx.fill();
    ctx.restore();
  }
  gradient(x: number, y: number, w: number, h: number, angle: number, from: unknown, to: unknown, alpha = 1) {
    const ctx = this.ctx;
    ctx.save();
    ctx.fillStyle = linearGradient(ctx, x, y, w, h, angle, from, to, alpha);
    ctx.fillRect(x, y, w, h);
    ctx.restore();
  }
  line(x1: number, y1: number, x2: number, y2: number, color: unknown, alpha = 1, width = 1) {
    const ctx = this.ctx;
    ctx.save();
    ctx.strokeStyle = cssColor(color, alpha);
    ctx.lineWidth = Math.max(0.5, width);
    ctx.beginPath();
    ctx.moveTo(x1, y1);
    ctx.lineTo(x2, y2);
    ctx.stroke();
    ctx.restore();
  }
  poly(points: number[], color: unknown, alpha = 1) {
    if (points.length < 6) return;
    const ctx = this.ctx;
    ctx.save();
    ctx.fillStyle = cssColor(color, alpha);
    ctx.beginPath();
    ctx.moveTo(points[0], points[1]);
    for (let i = 2; i + 1 < points.length; i += 2) ctx.lineTo(points[i], points[i + 1]);
    ctx.closePath();
    ctx.fill();
    ctx.restore();
  }
  polyline(points: number[], color: unknown, alpha = 1, width = 1) {
    if (points.length < 4) return;
    const ctx = this.ctx;
    ctx.save();
    ctx.strokeStyle = cssColor(color, alpha);
    ctx.lineWidth = Math.max(0.5, width);
    ctx.beginPath();
    ctx.moveTo(points[0], points[1]);
    for (let i = 2; i + 1 < points.length; i += 2) ctx.lineTo(points[i], points[i + 1]);
    ctx.stroke();
    ctx.restore();
  }
  path() { return new PathBuilder(); }
}

// ── Math/ASCII helpers (same formulas as kit.js) ─────────────────────────────
const hash = (a: number, b: number, c = 0) => {
  let h = Math.imul(a, 374761393) ^ Math.imul(b, 668265263) ^ Math.imul(c, 1442695041);
  h = Math.imul(h ^ (h >>> 13), 1274126177);
  return ((h ^ (h >>> 16)) >>> 0) / 4294967296;
};
const TAU = Math.PI * 2;
const lerp = (a: number, b: number, k: number) => a + (b - a) * k;
const clamp = (v: number, lo: number, hi: number) => (v < lo ? lo : v > hi ? hi : v);
const smoothstep = (e0: number, e1: number, x: number) => {
  const k = clamp((x - e0) / (e1 - e0), 0, 1);
  return k * k * (3 - 2 * k);
};
const __perm = new Uint8Array(512);
{
  const p = Array.from({ length: 256 }, (_, i) => i);
  for (let i = 255; i > 0; i--) {
    const j = Math.floor(hash(i, 7, 13) * (i + 1));
    [p[i], p[j]] = [p[j], p[i]];
  }
  for (let i = 0; i < 512; i++) __perm[i] = p[i & 255];
}
const __fade = (k: number) => k * k * k * (k * (k * 6 - 15) + 10);
const __gradDot = (h: number, x: number, y: number, z: number) => {
  const u = h < 8 ? x : y;
  const v = h < 4 ? y : h === 12 || h === 14 ? x : z;
  return ((h & 1) ? -u : u) + ((h & 2) ? -v : v);
};
const noise = (x: number, y: number, z = 0) => {
  x += 0.3183; y += 0.1781; z += 0.4142;
  const X = Math.floor(x) & 255, Y = Math.floor(y) & 255, Z = Math.floor(z) & 255;
  x -= Math.floor(x); y -= Math.floor(y); z -= Math.floor(z);
  const u = __fade(x), v = __fade(y), w = __fade(z), P = __perm;
  const A = P[X] + Y, AA = P[A] + Z, AB = P[A + 1] + Z, B = P[X + 1] + Y, BA = P[B] + Z, BB = P[B + 1] + Z;
  return lerp(
    lerp(
      lerp(__gradDot(P[AA] & 15, x, y, z), __gradDot(P[BA] & 15, x - 1, y, z), u),
      lerp(__gradDot(P[AB] & 15, x, y - 1, z), __gradDot(P[BB] & 15, x - 1, y - 1, z), u), v),
    lerp(
      lerp(__gradDot(P[AA + 1] & 15, x, y, z - 1), __gradDot(P[BA + 1] & 15, x - 1, y, z - 1), u),
      lerp(__gradDot(P[AB + 1] & 15, x, y - 1, z - 1), __gradDot(P[BB + 1] & 15, x - 1, y - 1, z - 1), u), v),
    w);
};
const fbm = (x: number, y: number, z = 0, octaves = 4) => {
  let sum = 0, amp = 1, norm = 0, f = 1;
  for (let i = 0; i < octaves; i++) {
    sum += amp * noise(x * f, y * f, z * f + i * 17.3);
    norm += amp; amp *= 0.5; f *= 2;
  }
  return sum / norm;
};
const rgb = (c: unknown): [number, number, number] => {
  const [r, g, b] = parseColor(c);
  return [r / 255, g / 255, b / 255];
};
const hex = (c: number[]) =>
  "#" + c.map((v) => Math.round(Math.min(1, Math.max(0, v)) * 255).toString(16).padStart(2, "0")).join("");
const mix = (a: number[], b: number[], k: number) => a.map((v, i) => v + (b[i] - v) * k);
const shade = (c: unknown, k: number) =>
  hex(mix(rgb(c), k > 0 ? [1, 1, 1] : [0, 0, 0], Math.abs(k)));
const glyph = (set: string, x: number, y: number, t: number) =>
  set[Math.floor(hash(x, y, Math.floor(t * 1.2 + hash(y, x) * 7)) * set.length)];
const ell = (x: number, y: number, cx: number, cy: number, rx: number, ry: number) =>
  ((x - cx) / rx) ** 2 + ((y - cy) / ry) ** 2;
const drift = (cols: number, f: number, t: number, v: number, w: number) => {
  const span = cols + w * 2;
  return ((f * span + t * v) % span) - w;
};
const near = (x: number, y: number, fg: unknown, a = 0.3, odds = 0.5) =>
  hash(x, y, 3) < odds ? { fg, a } : undefined;
const twinkle = (x: number, y: number, t: number, fg: unknown, odds: number) => {
  const s = hash(x, y, 9);
  if (s < odds)
    return { ch: s < odds / 3 ? "+" : ".", fg, a: 0.2 + 0.5 * (0.5 + 0.5 * Math.sin(t * (1 + s * 200) + s * 1000)) };
};
const rising = (x: number, y: number, t: number, v: number, odds: number) =>
  hash(x, Math.floor(y + t * v), 11) < odds;
const sketch = (w: number, h: number, parts: [number, number, string][]) => {
  const grid = Array.from({ length: h }, () => Array(w).fill("."));
  for (const [r, c, s] of parts)
    [...s].forEach((ch, i) => {
      if (ch !== " " && grid[r]?.[c + i]) grid[r][c + i] = ch;
    });
  return grid.map((r) => r.join(""));
};
const shape = (w: number, h: number, at: (x: number, y: number) => string) =>
  Array.from({ length: h }, (_, y) => Array.from({ length: w }, (_, x) => at(x, y)).join(""));
const flip = (art: string[]) => art.map((r) => [...r].reverse().join(""));
const frame = (frames: any[], t: number, rate: number, phase = 0) =>
  frames[Math.floor(t * rate + phase) % frames.length];
const tint = (bg: unknown, fg: unknown, alphas: number[]) =>
  Object.fromEntries(alphas.map((a, i) => [String(i + 1), { bg, fg, a }]));
const pixels = (rows: string[], palette: Record<string, unknown>) => {
  const runs: [number, number, number, unknown][] = [];
  rows.forEach((line, row) => {
    for (let col = 0; col < line.length; ) {
      const ch = line[col];
      let len = 1;
      while (line[col + len] === ch) len++;
      if (ch !== "." && ch !== " " && palette[ch] !== undefined) runs.push([row, col, len, palette[ch]]);
      col += len;
    }
  });
  return { w: Math.max(0, ...rows.map((r) => r.length)), h: rows.length, runs };
};

const GLYPHS = "St%;:X";
const LOOSE = ".:',o";

// ── Install globals the vendored scene files expect ──────────────────────────
const g = globalThis as any;
g.SCENES = SCENES;
g.CELL = 22;
g.SIDE = 0;
g.TAU = TAU;
g.hash = hash; g.noise = noise; g.fbm = fbm;
g.lerp = lerp; g.clamp = clamp; g.smoothstep = smoothstep;
g.rgb = rgb; g.hex = hex; g.mix = mix; g.shade = shade;
g.glyph = glyph; g.ell = ell; g.drift = drift; g.near = near;
g.twinkle = twinkle; g.rising = rising; g.sketch = sketch; g.shape = shape;
g.flip = flip; g.frame = frame; g.tint = tint; g.pixels = pixels;
g.path = () => new PathBuilder();
g.GLYPHS = GLYPHS; g.LOOSE = LOOSE;
g.root = { dataset: {} as Record<string, string | undefined> };

// ── Cell/sprite engine (mirrors kit.js __ascii/__put) ────────────────────────
interface CellSpec { bg?: string; fg?: string; a?: number; ch?: string }

const halos = new WeakMap<string[], [number, number][]>();
function haloOf(art: string[]): [number, number][] {
  let out = halos.get(art);
  if (!out) {
    const on = (x: number, y: number) => (art[y]?.[x] ?? ".") !== ".";
    out = [];
    for (let y = -1; y <= art.length; y++)
      for (let x = -1; x <= art[0].length; x++)
        if (!on(x, y) && [-1, 0, 1].some((i) => [-1, 0, 1].some((j) => on(x + i, y + j))) && hash(x + 50, y + 50, 5) < 0.45)
          out.push([x, y]);
    halos.set(art, out);
  }
  return out;
}

const artCellsCache = new WeakMap<object, Map<object, any[]>>();
function cellsOf(art: string[], pal: Record<string, CellSpec>): any[] {
  let byPal = artCellsCache.get(art);
  if (!byPal) artCellsCache.set(art, (byPal = new Map()));
  let cells = byPal.get(pal);
  if (!cells) {
    cells = [];
    for (let gy = 0; gy < art.length; gy++) {
      const row = art[gy];
      for (let gx = 0; gx < row.length; gx++) {
        const c = pal[row[gx]];
        if (c) cells.push(gx, gy, c);
      }
    }
    byPal.set(pal, cells);
  }
  return cells;
}

function putCell(
  ctx: CanvasRenderingContext2D, cell: number, glyphSize: number,
  px: number, py: number, c: CellSpec, sx: number, sy: number, t: number, m: number,
) {
  const a0 = (c.a ?? 1) * m;
  const a = a0 > 1 ? 1 : a0 > 0 ? a0 : 0;
  if (a < 0.01) return;
  if (c.bg) {
    ctx.save();
    ctx.globalAlpha = a;
    ctx.fillStyle = cssColor(c.bg, 1);
    ctx.beginPath();
    if (typeof ctx.roundRect === "function") ctx.roundRect(px + 2, py + 2, cell - 4, cell - 4, 3);
    else ctx.rect(px + 2, py + 2, cell - 4, cell - 4);
    ctx.fill();
    ctx.restore();
  }
  if (!c.fg) return;
  let ch = c.ch;
  if (ch == null) {
    const codes = c.bg ? GLYPHS : LOOSE;
    ch = codes[Math.floor(hash(sx, sy, Math.floor(t * 1.2 + hash(sy, sx) * 7)) * codes.length)];
  } else if (!ch) return;
  ctx.save();
  ctx.globalAlpha = a;
  ctx.fillStyle = cssColor(c.fg, 1);
  ctx.font = `${glyphSize}px monospace`;
  ctx.textAlign = "center";
  ctx.textBaseline = "middle";
  ctx.fillText(ch, px + cell / 2, py + cell / 2 + 1);
  ctx.restore();
}

function drawAscii(gfx: SceneGraphics, scene: SceneDef, t: number, cell: number) {
  const ctx = gfx.ctx;
  const W = gfx.width, H = gfx.height;
  const cols = Math.ceil(W / cell), rows = Math.ceil(H / cell);
  const glyphSize = Math.round((cell * 13) / 22);
  // Faint grid (kit draws it under everything).
  ctx.save();
  ctx.strokeStyle = "rgba(160,180,255,0.05)";
  ctx.lineWidth = 1;
  ctx.beginPath();
  for (let x = 0; x <= cols; x++) { ctx.moveTo(x * cell, 0); ctx.lineTo(x * cell, H); }
  for (let y = 0; y <= rows; y++) { ctx.moveTo(0, y * cell); ctx.lineTo(W, y * cell); }
  ctx.stroke();
  ctx.restore();

  if (scene.cell) {
    for (let y = 0; y < rows; y++)
      for (let x = 0; x < cols; x++) {
        const c = scene.cell(x, y, cols, rows, t) as CellSpec | undefined;
        if (c) putCell(ctx, cell, glyphSize, x * cell, y * cell, c, x, y, t, 1);
      }
  }
  const sprites: any[] = scene.sprites?.(cols, rows, t) ?? [];
  for (const s of sprites) {
    const ox = s.x * cell, oy = s.y * cell;
    const m = s.a ?? 1, k = (s.key ?? 0) * 997;
    const bw = s.art ? s.art[0].length : s.w;
    const bh = s.art ? s.art.length : s.h;
    if (ox > W + cell * 4 || oy > H + cell * 4 || ox + (bw + 4) * cell < 0 || oy + (bh + 4) * cell < 0) continue;
    if (s.glow) {
      gfx.glow(ox + (bw / 2) * cell, oy + (bh / 2) * cell, s.glow.r * cell, s.glow.color, Math.min(1, s.glow.a));
    }
    const cells: any[] = [];
    if (s.art) {
      const own = cellsOf(s.art, s.pal);
      for (let i = 0; i < own.length; i += 3) cells.push(own[i], own[i + 1], own[i + 2], own[i] + k, own[i + 1]);
    } else {
      for (let gy = 0; gy < s.h; gy++)
        for (let gx = 0; gx < s.w; gx++) {
          const f = s.field(gx, gy);
          if (f) cells.push(gx, gy, f.c, (f.sx ?? gx) + k, f.sy ?? gy);
        }
    }
    if (s.shadow) {
      const shadow: CellSpec = { bg: s.shadow, fg: s.shadow, ch: "", a: 0.4 * m };
      for (let i = 0; i < cells.length; i += 5)
        if (cells[i + 2].bg) putCell(ctx, cell, glyphSize, ox + (cells[i] + 0.8) * cell, oy + (cells[i + 1] + 0.8) * cell, shadow, 0, 0, t, 1);
    }
    if (s.halo && s.art) {
      const halo: CellSpec = { fg: s.halo, a: 0.3 * m };
      for (const at of haloOf(s.art)) putCell(ctx, cell, glyphSize, ox + at[0] * cell, oy + at[1] * cell, halo, at[0] + k, at[1], t, 1);
    }
    for (let i = 0; i < cells.length; i += 5)
      putCell(ctx, cell, glyphSize, ox + cells[i] * cell, oy + cells[i + 1] * cell, cells[i + 2], cells[i + 3], cells[i + 4], t, m);
  }
}

/** Draw one frame: pixel scene first, then ASCII cells/sprites (kit order). */
export function drawSceneFrame(gfx: SceneGraphics, scene: SceneDef, t: number, cellPx: number) {
  const most = typeof scene.size === "number" ? scene.size : 22;
  const cell = Math.max(8, Math.min(cellPx, most));
  (globalThis as any).CELL = cell;
  gfx.t = t;
  currentGfx = gfx;
  try {
    gfx.resetTransform();
    if (scene.draw) scene.draw(gfx, t);
    gfx.resetTransform();
    if (scene.cell || scene.sprites) drawAscii(gfx, scene, t, cell);
    gfx.resetTransform();
  } finally {
    currentGfx = null;
  }
}

export function getScene(name: string | undefined): SceneDef | undefined {
  return name ? SCENES[name] : undefined;
}
