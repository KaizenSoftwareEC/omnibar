import { useTranslation } from "react-i18next";
import { isTauri } from "../api";
import { Button } from "./ui/Button";

/**
 * Custom themed titlebar for frameless windows (decorations:false).
 * The bar itself is the drag region; buttons use the Tauri window API.
 * Close hides the window (tray app keeps running; use tray Quit to exit).
 * Renders nothing outside the desktop app (no fake window chrome in browser).
 */
export function WindowTitleBar({
  title,
  variant = "full",
}: {
  title: string;
  /** "closeOnly": floating bar/panel chrome — no minimize/maximize at all. */
  variant?: "full" | "closeOnly";
}) {
  const { t } = useTranslation();
  if (!isTauri) return null;
  const act = async (kind: "min" | "max" | "close") => {
    try {
      const { getCurrentWindow } = await import("@tauri-apps/api/window");
      const w = getCurrentWindow();
      if (kind === "min") await w.minimize();
      else if (kind === "max") await w.toggleMaximize();
      else await w.hide();
    } catch {
      /* window already gone */
    }
  };
  return (
    <div
      className="window-titlebar"
      onMouseDown={(e) => {
        // Manual drag (docs pattern): left-button press on the bar drags the
        // window; double-click toggles maximize. Buttons are excluded.
        if (e.button !== 0) return;
        if ((e.target as HTMLElement).closest("button")) return;
        void (async () => {
          try {
            const { getCurrentWindow } = await import("@tauri-apps/api/window");
            const w = getCurrentWindow();
            if (e.detail === 2) {
              if (variant === "full") await w.toggleMaximize();
            } else await w.startDragging();
          } catch {
            /* window gone */
          }
        })();
      }}
    >
      <span className="window-title">{title}</span>
      <div className="win-controls">
        {variant === "full" && (
          <>
            <Button className="win-btn" aria-label={t("win.minimize")} onClick={() => void act("min")}>
              −
            </Button>
            <Button className="win-btn" aria-label={t("win.maximize")} onClick={() => void act("max")}>
              ▢
            </Button>
          </>
        )}
        <Button className="win-btn" aria-label={t("win.close")} onClick={() => void act("close")}>
          ✕
        </Button>
      </div>
    </div>
  );
}
