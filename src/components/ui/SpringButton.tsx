import { forwardRef, type ButtonHTMLAttributes } from "react";
import { cn } from "./cn";

type Variant = "primary" | "secondary" | "ghost" | "danger";
type Size = "sm" | "md" | "lg";

interface Props extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: Variant;
  size?: Size;
}

const VARIANT: Record<Variant, string> = {
  primary:
    "bg-brand-600 text-white shadow-control hover:bg-brand-700 disabled:bg-chrome-200 disabled:text-ink-400 disabled:shadow-none",
  secondary:
    "bg-white text-ink-900 shadow-control ring-1 ring-inset ring-black/[0.08] hover:bg-chrome-100 disabled:bg-chrome-100 disabled:text-ink-300 disabled:shadow-none",
  ghost: "bg-transparent text-brand-600 hover:bg-brand-50 disabled:text-ink-300",
  danger:
    "bg-system-red text-white shadow-control hover:brightness-95 disabled:bg-chrome-200 disabled:text-ink-400 disabled:shadow-none",
};

const SIZE: Record<Size, string> = {
  sm: "h-7 px-3 text-caption rounded-control",
  md: "h-8 px-3.5 text-body rounded-control",
  lg: "h-10 px-5 text-body rounded-group",
};

/**
 * 按钮原语。
 * 反馈发生在 pointer-down（`.press` 的 :active 缩放），不等松手。
 */
export const SpringButton = forwardRef<HTMLButtonElement, Props>(
  function SpringButton({ variant = "secondary", size = "md", className, ...rest }, ref) {
    return (
      <button
        ref={ref}
        type="button"
        {...rest}
        className={cn(
          "press inline-flex select-none items-center justify-center gap-1.5 font-medium",
          "disabled:cursor-not-allowed",
          VARIANT[variant],
          SIZE[size],
          className
        )}
      />
    );
  }
);
