import { useState, type ReactNode } from "react";
import { AnimatePresence, motion } from "motion/react";
import { ChevronRight } from "lucide-react";
import { cn } from "./cn";
import { SPRING, motionTransition, prefersReducedMotion } from "./spring";

interface Props {
  title: string;
  children: ReactNode;
  defaultOpen?: boolean;
  /** 收起时右侧显示的一行摘要（例如「3 项已配置」） */
  summary?: string;
  /** true 时展开体无外层内边距，适合直接承载 SettingRow 列表避免双层套框 */
  flush?: boolean;
  className?: string;
}

/**
 * 二级披露（Disclosure）。
 * 高级参数默认收起 —— 把常见路径放第一眼，高级选项退后一层。
 * 展开/收起走同一条路径（对称），随时可打断。
 */
export function Disclosure({
  title,
  children,
  defaultOpen = false,
  summary,
  flush = false,
  className,
}: Props) {
  const [open, setOpen] = useState(defaultOpen);
  const reduced = prefersReducedMotion();

  return (
    <div className={cn("inset-group overflow-hidden", className)}>
      <button
        type="button"
        onClick={() => setOpen((v) => !v)}
        aria-expanded={open}
        className="press flex min-h-[44px] w-full items-center gap-2 px-3.5 py-2 text-left hover:bg-chrome-100/70"
      >
        <span className="flex-1 text-body text-ink-900">{title}</span>
        {!open && summary && (
          <span className="truncate text-caption text-ink-400">{summary}</span>
        )}
        <motion.span
          animate={{ rotate: open ? 90 : 0 }}
          transition={motionTransition(SPRING)}
          className="text-ink-400"
        >
          <ChevronRight className="h-4 w-4" strokeWidth={2} />
        </motion.span>
      </button>

      <AnimatePresence initial={false}>
        {open && (
          <motion.div
            key="body"
            initial={reduced ? { opacity: 0 } : { opacity: 0, height: 0 }}
            animate={reduced ? { opacity: 1 } : { opacity: 1, height: "auto" }}
            exit={reduced ? { opacity: 0 } : { opacity: 0, height: 0 }}
            transition={motionTransition(SPRING)}
            className="overflow-hidden"
          >
            <div
              className={cn(
                "border-t border-black/[0.08]",
                flush ? "divide-y divide-black/[0.08]" : "px-3.5 py-3"
              )}
            >
              {children}
            </div>
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}
