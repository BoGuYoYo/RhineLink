import type { ReactNode } from "react";
import { cn } from "./cn";

interface InsetGroupProps {
  title?: string;
  footer?: string;
  children: ReactNode;
  className?: string;
}

/**
 * macOS 系统设置 Inset Grouped List 容器。
 * 浅灰画布上的白色圆角分组块 + 1px 细分割线；层级由字重与留白建立，不到处画边框。
 */
export function InsetGroup({ title, footer, children, className }: InsetGroupProps) {
  return (
    <section className={cn("space-y-2", className)}>
      {title && (
        <h3 className="px-3 text-caption font-medium uppercase tracking-[0.04em] text-ink-500">
          {title}
        </h3>
      )}
      <div className="inset-group overflow-hidden">{children}</div>
      {footer && <p className="px-3 text-caption text-ink-400">{footer}</p>}
    </section>
  );
}

interface SettingRowProps {
  label: string;
  hint?: string;
  icon?: ReactNode;
  children?: ReactNode;
  className?: string;
  /** 行本身可点击（用于「点击即复制」等） */
  onClick?: () => void;
}

/**
 * 左标签右控件的设置行。控件紧挨它所影响的对象 —— 需要解释文字说明映射太弱。
 */
export function SettingRow({
  label,
  hint,
  icon,
  children,
  className,
  onClick,
}: SettingRowProps) {
  const Tag = onClick ? "button" : "div";
  return (
    <Tag
      {...(onClick ? { type: "button" as const, onClick } : {})}
      className={cn(
        "flex min-h-[44px] w-full items-center gap-3 px-3.5 py-2 text-left",
        onClick && "press hover:bg-chrome-100/70",
        className
      )}
    >
      {icon && <span className="shrink-0 text-ink-500">{icon}</span>}
      <span className="min-w-0 flex-1">
        <span className="block truncate text-body text-ink-900">{label}</span>
        {hint && <span className="block truncate text-caption text-ink-400">{hint}</span>}
      </span>
      {children && <span className="flex shrink-0 items-center gap-2">{children}</span>}
    </Tag>
  );
}
