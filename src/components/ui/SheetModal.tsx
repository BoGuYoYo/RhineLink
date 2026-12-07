import { useEffect, type ReactNode } from "react";
import { AnimatePresence, motion } from "motion/react";
import { cn } from "./cn";
import { SPRING, motionTransition, prefersReducedMotion } from "./spring";

interface Props {
  open: boolean;
  onClose: () => void;
  title?: string;
  children: ReactNode;
  /** 承载内容宽度；inspector 用于右侧滑出抽屉 */
  variant?: "center" | "inspector";
  footer?: ReactNode;
  className?: string;
}

/**
 * Sheet / Modal。
 * - 模态任务：遮罩压暗 + 背景轻微退后聚焦；
 * - 进出沿同一条路径（对称），锚定同一 origin；
 * - 弹簧可打断：关闭途中重新打开不会等动画结束才响应。
 */
export function SheetModal({
  open,
  onClose,
  title,
  children,
  variant = "center",
  footer,
  className,
}: Props) {
  const reduced = prefersReducedMotion();

  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [open, onClose]);

  const isInspector = variant === "inspector";

  return (
    <AnimatePresence>
      {open && (
        <div
          className={cn(
            "fixed inset-0 z-50 flex",
            isInspector ? "justify-end" : "items-center justify-center p-6"
          )}
        >
          <motion.div
            aria-hidden="true"
            onClick={onClose}
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
            transition={motionTransition()}
            className="absolute inset-0 bg-black/25"
          />

          <motion.div
            role="dialog"
            aria-modal="true"
            aria-label={title}
            initial={
              reduced
                ? { opacity: 0 }
                : isInspector
                ? { x: "100%" }
                : { opacity: 0, scale: 0.96, y: 8 }
            }
            animate={
              reduced
                ? { opacity: 1 }
                : isInspector
                ? { x: 0 }
                : { opacity: 1, scale: 1, y: 0 }
            }
            exit={
              reduced
                ? { opacity: 0 }
                : isInspector
                ? { x: "100%" }
                : { opacity: 0, scale: 0.96, y: 8 }
            }
            transition={motionTransition(SPRING)}
            className={cn(
              "material-popover relative flex max-h-full flex-col overflow-hidden",
              isInspector
                ? "h-full w-[400px] rounded-l-2xl"
                : "w-full max-w-md rounded-2xl",
              className
            )}
          >
            {title && (
              <header className="shrink-0 px-5 pb-2 pt-4">
                <h2 className="text-heading text-ink-900">{title}</h2>
              </header>
            )}
            <div className="min-h-0 flex-1 overflow-y-auto px-5 pb-4">{children}</div>
            {footer && (
              <footer className="flex shrink-0 items-center justify-end gap-2 border-t border-black/[0.08] px-5 py-3">
                {footer}
              </footer>
            )}
          </motion.div>
        </div>
      )}
    </AnimatePresence>
  );
}
