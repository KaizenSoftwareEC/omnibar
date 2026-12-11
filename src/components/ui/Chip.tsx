import type { ReactNode } from "react";
import "./ui.css";

export type ChipTone = "ok" | "warn" | "bad";

/** Centralized status chip; tone maps to semantic theme colors. */
export function Chip({ tone, children }: { tone: ChipTone; children: ReactNode }) {
  return <span className={`ui-chip ui-chip-${tone}`}>{children}</span>;
}
