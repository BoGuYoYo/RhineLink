import { motion } from "motion/react";
import { useId } from "react";
import { cn } from "./cn";
import { SPRING_SNAPPY, motionTransition } from "./spring";

export interface SegmentOption<T extends string> {
  value: T;
  label: string;
  disabled?: boolean;
}

interface Props<T extends string> {
  options: ReadonlyArray<SegmentOption<T>>;
  value: T;
  onChange: (value: T) => void;
  size?: "sm" | "md";
  className?: string;
  /** 传入后滑块跨组连续滑动（layoutId 共享） */
  layoutGroup?: string;
  ariaLabel?: string;
}

/**
 * Apple Segmented Control。
 * 选中态是一个从当前值出发、可用弹簧打断的连续滑块（layoutId），
 * 而非逐项淡入淡出 —— 用户能看见「选中」移动到了哪里。
 */
export function SegmentedControl<T extends string>({
  options,
  value,
  onChange,
  size = "md",
  className,
  layoutGroup,
  ariaLabel,
}: Props<T>) {
  const autoId = useId();
  const layoutId = layoutGroup ?? autoId;
  const height = size === "sm" ? "h-7" : "h-8";

  return (
    <div
      role="radiogroup"
      aria-label={ariaLabel}
      className={cn(
        "inline-flex select-none items-center gap-0.5 rounded-control bg-chrome-200/80 p-0.5",
        className
      )}
    >
      {options.map((opt) => {
        const active = opt.value === value;
        return (
          <button
            key={opt.value}
            type="button"
            role="radio"
            aria-checked={active}
            disabled={opt.disabled}
            onClick={() => onChange(opt.value)}
            className={cn(
              "relative flex-1 whitespace-nowrap rounded-[6px] px-3 font-medium transition-colors",
              height,
              size === "sm" ? "text-caption" : "text-body",
              active ? "text-ink-900" : "text-ink-500 hover:text-ink-900",
              opt.disabled && "cursor-not-allowed opacity-40"
            )}
          >
            {active && (
              <motion.span
                layoutId={layoutId}
                transition={motionTransition(SPRING_SNAPPY)}
                className="absolute inset-0 rounded-[6px] bg-white shadow-control"
              />
            )}
            <span className="relative z-10">{opt.label}</span>
          </button>
        );
      })}
    </div>
  );
}
