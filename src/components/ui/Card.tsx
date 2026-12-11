import type { HTMLAttributes, ReactNode } from "react";
import "./ui.css";

/** Centralized themed surface used for provider cards and panels. */
export function Card({ children, className = "", ...rest }: HTMLAttributes<HTMLElement> & { children: ReactNode }) {
  return (
    <section className={`ui-card ${className}`.trim()} {...rest}>
      {children}
    </section>
  );
}
