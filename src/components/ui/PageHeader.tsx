import type { ReactNode } from "react";
import { cn } from "./cn";

interface PageHeaderProps {
  title: string;
  /** 右侧操作区：页面级操作归属到页面右上角，控件靠近它作用的对象 */
  actions?: ReactNode;
  className?: string;
}

/**
 * 页面标题。硬规则：标题不配长副标题（≤10 字或省略）。
 * 层级由字重 + 留白建立，不用边框。
 */
export function PageHeader({ title, actions, className }: PageHeaderProps) {
  return (
    <header
      className={cn(
        "mb-5 flex items-center justify-between gap-4",
        className
      )}
    >
      <h1 className="text-title text-ink-900">{title}</h1>
      {actions && <div className="flex shrink-0 items-center gap-2">{actions}</div>}
    </header>
  );
}

interface CardProps {
  children: ReactNode;
  className?: string;
  /** elevated 用于承载主路径的 Hero 卡片 */
  elevated?: boolean;
}

export function Card({ children, className, elevated }: CardProps) {
  return (
    <div
      className={cn(
        "rounded-group bg-white",
        elevated ? "shadow-floating" : "shadow-card",
        className
      )}
    >
      {children}
    </div>
  );
}

type Tone = "neutral" | "brand" | "green" | "amber" | "red";

const TONE: Record<Tone, string> = {
  neutral: "bg-chrome-200/80 text-ink-500 ring-1 ring-inset ring-black/[0.04]",
  brand: "bg-brand-50 text-brand-700 ring-1 ring-inset ring-brand-600/15",
  green: "bg-system-green/12 text-[#248A3D] ring-1 ring-inset ring-system-green/20",
  amber: "bg-system-amber/14 text-[#B26A00] ring-1 ring-inset ring-system-amber/25",
  red: "bg-system-red/12 text-system-red ring-1 ring-inset ring-system-red/20",
};

interface PillProps {
  tone?: Tone;
  children: ReactNode;
  className?: string;
  title?: string;
}

/** 极简状态徽章：11px 微松字距 */
export function Pill({ tone = "neutral", children, className, title }: PillProps) {
  return (
    <span
      title={title}
      className={cn(
        "inline-flex shrink-0 items-center gap-1 rounded-pill px-2 py-0.5 text-caption font-medium tabular-nums",
        TONE[tone],
        className
      )}
    >
      {children}
    </span>
  );
}

/** 状态圆点 */
export function Dot({ tone = "neutral" }: { tone?: Tone }) {
  const color =
    tone === "green"
      ? "bg-system-green"
      : tone === "amber"
      ? "bg-system-amber"
      : tone === "red"
      ? "bg-system-red"
      : tone === "brand"
      ? "bg-brand-600"
      : "bg-chrome-500";
  return <span className={cn("h-2 w-2 shrink-0 rounded-full", color)} />;
}

interface EmptyStateProps {
  icon?: ReactNode;
  title: string;
  action?: ReactNode;
}

export function EmptyState({ icon, title, action }: EmptyStateProps) {
  return (
    <div className="flex flex-col items-center justify-center gap-3 px-6 py-14 text-center">
      {icon && <span className="text-ink-300">{icon}</span>}
      <p className="text-body text-ink-500">{title}</p>
      {action}
    </div>
  );
}
