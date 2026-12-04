import type { LinkKind } from "@/api/tauri";
import { Radio, WifiOff, Zap } from "lucide-react";

interface Props {
  online: boolean;
  link: LinkKind;
  latencyMs?: number | null;
  size?: "sm" | "md";
}

export function LatencyBadge({
  online,
  link,
  latencyMs,
  size = "sm",
}: Props) {
  const padding =
    size === "md" ? "px-2.5 py-1 text-xs" : "px-2 py-0.5 text-[11px]";

  if (!online) {
    return (
      <span
        className={`inline-flex shrink-0 items-center gap-1 rounded-full bg-chrome-200 font-medium text-ink-500 ${padding}`}
      >
        <WifiOff className="h-3 w-3" strokeWidth={1.75} />
        离线
      </span>
    );
  }

  if (link.kind === "direct") {
    return (
      <span
        title={`直连通道: ${link.endpoint}`}
        className={`inline-flex shrink-0 items-center gap-1 rounded-full border border-emerald-200 bg-emerald-50 font-medium text-emerald-700 tabular-nums ${padding}`}
      >
        <Zap className="h-3 w-3" strokeWidth={1.75} />
        直连{latencyMs != null ? ` ${latencyMs}ms` : ""}
      </span>
    );
  }

  if (link.kind === "relay") {
    return (
      <span
        title="当前经 DERP 中继，游戏延迟可能偏高，可在链路诊断页排查 UDP 穿透"
        className={`inline-flex shrink-0 items-center gap-1 rounded-full border border-amber-200 bg-amber-50 font-medium text-amber-700 tabular-nums ${padding}`}
      >
        <Radio className="h-3 w-3" strokeWidth={1.75} />
        DERP({link.region}){latencyMs != null ? ` ${latencyMs}ms` : ""}
      </span>
    );
  }

  return (
    <span
      className={`inline-flex shrink-0 items-center gap-1 rounded-full border border-brand-100 bg-brand-50 font-medium text-brand-700 tabular-nums ${padding}`}
    >
      在线{latencyMs != null ? ` ${latencyMs}ms` : ""}
    </span>
  );
}
