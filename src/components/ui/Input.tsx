import type { InputHTMLAttributes } from "react";
import "./ui.css";

/**
 * Centralized text input. A real <input> element is unavoidable for typing,
 * but all presentation comes from theme tokens — and numeric fields use
 * inputMode="numeric" text inputs, never native number spinners.
 */
export function Input({ className = "", ...rest }: InputHTMLAttributes<HTMLInputElement>) {
  return <input className={`ui-input ${className}`.trim()} {...rest} />;
}
