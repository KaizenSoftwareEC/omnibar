import type { ButtonHTMLAttributes } from "react";
import "./ui.css";

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: "primary" | "ghost";
}

/** Centralized button: themed by tokens, no native widget styling. */
export function Button({ variant = "ghost", className = "", type = "button", ...rest }: ButtonProps) {
  const variantClass = variant === "primary" ? " ui-btn-primary" : "";
  return <button type={type} className={`ui-btn${variantClass} ${className}`.trim()} {...rest} />;
}
