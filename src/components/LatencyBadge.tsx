import type { LinkKind } from "@/api/tauri";
import { Pill } from "@/components/ui";

interface Props {
  online: boolean;
  link: LinkKind;
  latencyMs?: number | null;
}

/** 极简链路徽章：只说「直连 / 中继」与延迟，解释性文字收进 title */
export function LatencyBadge({ online, link, latencyMs }: Props) {
  if (!online) return <Pill tone="neutral">离线</Pill>;

  if (link.kind === "direct") {
    return (
      <Pill tone="green" title={`直连 ${link.endpoint}`}>
        直连{latencyMs != null ? ` ${latencyMs}ms` : ""}
      </Pill>
    );
  }

  if (link.kind === "relay") {
    return (
      <Pill tone="amber" title="经中继转发，延迟偏高">
        中继{latencyMs != null ? ` ${latencyMs}ms` : ""}
      </Pill>
    );
  }

  return (
    <Pill tone="brand">
      在线{latencyMs != null ? ` ${latencyMs}ms` : ""}
    </Pill>
  );
}
