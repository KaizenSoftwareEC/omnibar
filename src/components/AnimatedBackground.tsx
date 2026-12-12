import { useEffect, useRef } from "react";
import { SceneGraphics, drawSceneFrame, getScene, type SceneThemeColors } from "../scenes/runtime";
import "../scenes/loader";

export interface AnimatedThemeDef {
  scene?: string;
  sky?: readonly string[];
  veil?: number;
  cell?: number;
  bg: string;
  text: string;
  accent: string;
}

/**
 * Animated background for themes with a Gentle Shell scene: sky gradient,
 * then the scene (canvas pixel + ASCII layers), then the veil that calms
 * the middle behind the content. Static (single frame) under reduced
 * motion; pauses while the document is hidden.
 */
export function AnimatedBackground({
  themeDef,
  colors,
}: {
  themeDef: AnimatedThemeDef;
  colors: SceneThemeColors;
}) {
  const canvasRef = useRef<HTMLCanvasElement>(null);

  useEffect(() => {
    // Static themes have no scene: the CSS theme background must show
    // through untouched (never paint over it with a fallback color).
    if (!themeDef.scene) return;
    const canvas = canvasRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    const scene = getScene(themeDef.scene);
    const gfx = new SceneGraphics(ctx, colors);
    const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    const speed = 1;
    let raf = 0;
    let start = performance.now();
    let stopped = false;

    const resize = () => {
      const dpr = Math.min(1.5, window.devicePixelRatio || 1);
      const w = canvas.clientWidth;
      const h = canvas.clientHeight;
      if (w === 0 || h === 0) return;
      canvas.width = Math.round(w * dpr);
      canvas.height = Math.round(h * dpr);
      gfx.baseScale = dpr;
      gfx.width = w;
      gfx.height = h;
    };
    resize();
    const observer = new ResizeObserver(resize);
    observer.observe(canvas);

    const frame = (now: number) => {
      if (stopped) return;
      if (!document.hidden) {
        const t = reduced ? 2 : ((now - start) / 1000) * speed;
        ctx.setTransform(gfx.baseScale, 0, 0, gfx.baseScale, 0, 0);
        // Sky gradient under everything.
        if (themeDef.sky && themeDef.sky.length > 0) {
          const grad = ctx.createLinearGradient(0, 0, 0, gfx.height);
          themeDef.sky.forEach((c, i) => {
            grad.addColorStop(themeDef.sky!.length === 1 ? 0 : i / (themeDef.sky!.length - 1), c);
          });
          ctx.fillStyle = grad;
          ctx.fillRect(0, 0, gfx.width, gfx.height);
        } else {
          ctx.fillStyle = colors.bg;
          ctx.fillRect(0, 0, gfx.width, gfx.height);
        }
        if (scene) {
          try {
            drawSceneFrame(gfx, scene, t, themeDef.cell ?? 22);
          } catch (err) {
            console.warn("[omnibar] background scene failed", themeDef.scene, err);
            stopped = true;
          }
          // Veil: calm the middle toward bg so content stays readable.
          const veil = themeDef.veil ?? 0.45;
          if (veil > 0) {
            ctx.save();
            ctx.setTransform(gfx.baseScale, 0, 0, gfx.baseScale, 0, 0);
            ctx.globalAlpha = veil;
            ctx.fillStyle = colors.bg;
            ctx.fillRect(0, 0, gfx.width, gfx.height);
            ctx.restore();
          }
        }
        if (reduced) return; // one static frame is enough
      }
      raf = requestAnimationFrame(frame);
    };
    raf = requestAnimationFrame(frame);
    return () => {
      stopped = true;
      cancelAnimationFrame(raf);
      observer.disconnect();
    };
    // themeDef/colors identity changes restart the loop for the new theme.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [themeDef.scene, themeDef.sky, themeDef.bg, themeDef.text, themeDef.accent, themeDef.veil, themeDef.cell]);

  if (!themeDef.scene) return null;
  return <canvas ref={canvasRef} className="animated-bg" aria-hidden="true" />;
}
