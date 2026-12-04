import type { LinkKind } from "@/api/tauri";
import { Radio, WifiOff, Zap } from "lucide-react";

interface Props {
  online: boolean;
  link: LinkKind;
  latencyMs?: number | null;
}

export function LatencyBadge({ online, link, latencyMs }: Props) {
  if (!online) {
    return (
      <span className="inline-flex items-center gap-1.5 rounded-md border border-slate-700/80 bg-obsidian-800/80 px-2 py-0.5 text-xs text-slate-400">
        <WifiOff className="h-3 w-3" />
        离线
      </span>
    );
  }

  if (link.kind === "direct") {
    return (
      <span
        title={`直连通道: ${link.endpoint}`}
        className="inline-flex items-center gap-1.5 rounded-md border border-rhine-emerald/30 bg-rhine-emerald/10 px-2 py-0.5 text-xs font-medium text-rhine-emerald tabular-nums"
      >
        <Zap className="h-3 w-3" />
        直连{latencyMs != null ? ` ${latencyMs}ms` : ""}
      </span>
    );
  }

  if (link.kind === "relay") {
    return (
      <span
        title="当前经 DERP 中继，游戏延迟会偏高，可在诊断页检查 UDP 穿透"
        className="inline-flex items-center gap-1.5 rounded-md border border-rhine-amber/40 bg-rhine-amber/10 px-2 py-0.5 text-xs font-medium text-rhine-gold tabular-nums"
      >
        <Radio className="h-3 w-3" />
        DERP({link.region}){latencyMs != null ? ` ${latencyMs}ms` : ""}
      </span>
    );
  }

  return (
    <span className="inline-flex items-center gap-1.5 rounded-md border border-rhine-cyan/30 bg-rhine-cyan/10 px-2 py-0.5 text-xs text-rhine-cyan tabular-nums">
      在线{latencyMs != null ? ` ${latencyMs}ms` : ""}
    </span>
  );
}
