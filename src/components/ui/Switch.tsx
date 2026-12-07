import { motion } from "motion/react";
import { cn } from "./cn";
import { SPRING_SNAPPY, motionTransition } from "./spring";

interface Props {
  checked: boolean;
  onChange: (checked: boolean) => void;
  disabled?: boolean;
  id?: string;
  ariaLabel?: string;
  className?: string;
}

/**
 * Apple Toggle Switch。
 * 滑块位置由弹簧驱动且可打断；关闭「减少动态效果」时退回淡入。
 */
export function Switch({
  checked,
  onChange,
  disabled,
  id,
  ariaLabel,
  className,
}: Props) {
  return (
    <button
      id={id}
      type="button"
      role="switch"
      aria-checked={checked}
      aria-label={ariaLabel}
      disabled={disabled}
      onClick={() => onChange(!checked)}
      className={cn(
        "press relative inline-flex h-[22px] w-[38px] shrink-0 items-center rounded-pill p-[2px] transition-colors duration-150",
        checked ? "bg-brand-600" : "bg-chrome-400/70",
        disabled && "cursor-not-allowed opacity-45",
        className
      )}
    >
      <motion.span
        layout
        transition={motionTransition(SPRING_SNAPPY)}
        className={cn(
          "block h-[18px] w-[18px] rounded-full bg-white",
          checked ? "ml-auto" : "ml-0",
          "shadow-[0_1px_2px_rgba(0,0,0,0.2),0_0_0_0.5px_rgba(0,0,0,0.06)]"
        )}
      />
    </button>
  );
}
