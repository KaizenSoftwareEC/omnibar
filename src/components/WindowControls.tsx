import type { ReactNode } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useTranslation } from "react-i18next";
import { isTauri } from "../api";
import { Button } from "./ui/Button";

const appWindow = isTauri ? getCurrentWindow() : null;

/** Drag fallback for maximized windows: restore on first real move, then retry native drag. */
function retryDragWhenMoving(startX: number, startY: number, restart: () => Promise<void>) {
  const onMove = async (ev: MouseEvent) => {
    if (Math.hypot(ev.clientX - startX, ev.clientY - startY) < 6) return;
    cleanup();
    if (!appWindow) return;
    if (await appWindow.isMaximized().catch(() => false)) {
      await appWindow.toggleMaximize().catch(() => {});
      await restart().catch(() => {});
    }
  };
  const cleanup = () => {
    window.removeEventListener("mousemove", onMove);
    window.removeEventListener("mouseup", cleanup);
  };
  window.addEventListener("mousemove", onMove);
  window.addEventListener("mouseup", cleanup, { once: true });
}

function TitleIcon({ d, extra }: { d: string; extra?: ReactNode }) {
  return (
    <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round" aria-hidden="true">
      <path d={d} />
      {extra}
    </svg>
  );
}

const RefreshIcon = () => (
  <TitleIcon d="M20 12a8 8 0 1 1-2.34-5.66M20 3v5h-5" />
);
const WidgetIcon = () => (
  <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" aria-hidden="true">
    <rect x="3" y="9" width="18" height="6" rx="2" />
  </svg>
);
const GearIcon = () => (
  <TitleIcon
    d="M12 2v3M12 19v3M2 12h3M19 12h3M4.9 4.9l2.1 2.1M17 17l2.1 2.1M19.1 4.9L17 7M7 17l-2.1 2.1"
    extra={<circle cx="12" cy="12" r="3.2" />}
  />
);

/**
 * Custom themed titlebar for frameless windows (decorations:false), styled
 * after Gentle Shell's chrome: title left, quick-action icon buttons, then
 * minimize/maximize/close at the far right. The bar drags the window
 * (double-click toggles maximize). Close hides (tray app keeps running).
 * Renders nothing outside the desktop app (no fake window chrome in browser).
 */
type ResizeDir =
  | "East" | "North" | "NorthEast" | "NorthWest"
  | "South" | "SouthEast" | "SouthWest" | "West";

const RESIZE_DIRS: { dir: ResizeDir; className: string }[] = [
  { dir: "North", className: "rz-n" },
  { dir: "South", className: "rz-s" },
  { dir: "West", className: "rz-w" },
  { dir: "East", className: "rz-e" },
  { dir: "NorthWest", className: "rz-nw" },
  { dir: "NorthEast", className: "rz-ne" },
  { dir: "SouthWest", className: "rz-sw" },
  { dir: "SouthEast", className: "rz-se" },
];

/**
 * Invisible edge/corner grips for native resize dragging (Settings window).
 * Rendered only inside the resizable Settings window, never on the fixed
 * panel/widget surfaces.
 */
export function ResizeHandles() {
  if (!isTauri) return null;
  const onDown = (dir: ResizeDir) => (e: React.MouseEvent<HTMLDivElement>) => {
    if (e.button !== 0 || !appWindow) return;
    e.preventDefault();
    void appWindow.startResizeDragging(dir).catch(() => {});
    retryDragWhenMoving(e.clientX, e.clientY, () => appWindow!.startResizeDragging(dir));
  };
  return (
    <>
      {RESIZE_DIRS.map(({ dir, className }) => (
        <div key={dir} className={`resize-handle ${className}`} onMouseDown={onDown(dir)} />
      ))}
    </>
  );
}

export function WindowTitleBar({
  title,
  variant = "full",
  onRefresh,
  onToggleWidget,
  onSettings,
}: {
  title: string;
  /** "closeOnly": floating bar/panel chrome — no minimize/maximize at all. */
  variant?: "full" | "closeOnly";
  onRefresh?: () => void;
  onToggleWidget?: () => void;
  onSettings?: () => void;
}) {
  const { t } = useTranslation();
  if (!isTauri) return null;
  const act = async (kind: "min" | "max" | "close") => {
    if (!appWindow) return;
    try {
      if (kind === "min") await appWindow.minimize();
      else if (kind === "max") await appWindow.toggleMaximize();
      else await appWindow.hide();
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
        // closeOnly (panel): the window stays fixed at its spawn corner.
        if (variant === "closeOnly") return;
        if (e.button !== 0) return;
        if ((e.target as HTMLElement).closest("button")) return;
        if (!appWindow) return;
        if (e.detail === 2) {
          if (variant === "full") void appWindow.toggleMaximize().catch(() => {});
          return;
        }
        void appWindow.startDragging().catch(() => {});
        retryDragWhenMoving(e.clientX, e.clientY, () => appWindow!.startDragging());
      }}
    >
      <span className="window-title">{title}</span>
      {(onRefresh || onToggleWidget || onSettings) && (
        <div className="tb-actions">
          {onRefresh && (
            <Button className="tb-btn" aria-label={t("app.refresh")} title={t("app.refresh")} onClick={onRefresh}>
              <RefreshIcon />
            </Button>
          )}
          {onToggleWidget && (
            <Button className="tb-btn" aria-label={t("settings.widgetToggle")} title={t("settings.widgetToggle")} onClick={onToggleWidget}>
              <WidgetIcon />
            </Button>
          )}
          {onSettings && (
            <Button className="tb-btn" aria-label={t("nav.settings")} title={t("nav.settings")} onClick={onSettings}>
              <GearIcon />
            </Button>
          )}
        </div>
      )}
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
        <Button className="win-btn close" aria-label={t("win.close")} onClick={() => void act("close")}>
          ✕
        </Button>
      </div>
    </div>
  );
}
