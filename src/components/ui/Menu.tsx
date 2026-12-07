import { AnimatePresence, motion } from "motion/react";
import { ChevronDown } from "lucide-react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import { cn } from "./cn";
import { SPRING, motionTransition, prefersReducedMotion } from "./spring";

interface MenuProps {
  trigger: (props: { open: boolean; toggle: () => void }) => ReactNode;
  children: (close: () => void) => ReactNode;
  align?: "start" | "end";
  side?: "bottom" | "top";
  className?: string;
}

/**
 * 锚定于触发源的弹出菜单。
 * 空间一致性：菜单从触发它的按钮位置缩放展开（transform-origin 指向按钮），
 * 关闭沿同一条路径回去；减少动态效果时退回纯交叉淡入。
 */
export function Menu({
  trigger,
  children,
  align = "end",
  side = "bottom",
  className,
}: MenuProps) {
  const [open, setOpen] = useState(false);
  const rootRef = useRef<HTMLDivElement>(null);
  const reduced = prefersReducedMotion();

  useEffect(() => {
    if (!open) return;
    const onPointerDown = (e: PointerEvent) => {
      if (rootRef.current && !rootRef.current.contains(e.target as Node)) {
        setOpen(false);
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setOpen(false);
    };
    window.addEventListener("pointerdown", onPointerDown);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("pointerdown", onPointerDown);
      window.removeEventListener("keydown", onKey);
    };
  }, [open]);

  const originY = side === "top" ? "bottom" : "top";
  const originX = align === "end" ? "right" : "left";
  const offsetY = side === "top" ? 4 : -4;

  return (
    <div ref={rootRef} className={cn("relative", className)}>
      {trigger({ open, toggle: () => setOpen((v) => !v) })}
      <AnimatePresence>
        {open && (
          <motion.div
            role="menu"
            initial={reduced ? { opacity: 0 } : { opacity: 0, scale: 0.94, y: offsetY }}
            animate={reduced ? { opacity: 1 } : { opacity: 1, scale: 1, y: 0 }}
            exit={reduced ? { opacity: 0 } : { opacity: 0, scale: 0.94, y: offsetY }}
            transition={motionTransition(SPRING)}
            style={{
              transformOrigin: `${originY} ${originX}`,
            }}
            className={cn(
              "material-popover absolute z-40 min-w-[180px] overflow-hidden rounded-xl p-1",
              side === "top" ? "bottom-full mb-1.5" : "top-full mt-1.5",
              align === "end" ? "right-0" : "left-0"
            )}
          >
            {children(() => setOpen(false))}
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}

interface MenuItemProps {
  onSelect: () => void;
  icon?: ReactNode;
  children: ReactNode;
  destructive?: boolean;
  disabled?: boolean;
}

export function MenuItem({
  onSelect,
  icon,
  children,
  destructive,
  disabled,
}: MenuItemProps) {
  return (
    <button
      type="button"
      role="menuitem"
      disabled={disabled}
      onClick={onSelect}
      className={cn(
        "press flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-left text-body",
        destructive ? "text-system-red" : "text-ink-900",
        disabled ? "cursor-not-allowed opacity-40" : "hover:bg-chrome-200/70"
      )}
    >
      {icon && (
        <span className={cn("shrink-0", destructive ? "text-system-red" : "text-ink-500")}>
          {icon}
        </span>
      )}
      <span className="flex-1 truncate">{children}</span>
    </button>
  );
}

/** 菜单分组小标 */
export function MenuLabel({ children }: { children: ReactNode }) {
  return (
    <div className="px-2.5 pb-1 pt-2 text-caption font-medium uppercase tracking-[0.04em] text-ink-400">
      {children}
    </div>
  );
}

export function MenuSeparator() {
  return <div className="my-1 h-px bg-black/[0.08]" />;
}

export function Chevron({ open }: { open: boolean }) {
  return (
    <ChevronDown
      className={cn("h-4 w-4 transition-transform", open && "rotate-180")}
      strokeWidth={2}
    />
  );
}
