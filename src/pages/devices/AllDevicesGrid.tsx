import { useMemo, useState } from "react";
import { Monitor, Plus, Search } from "lucide-react";
import type { TsPeer } from "@/api/tauri";
import { LatencyBadge } from "@/components/LatencyBadge";
import { Card, EmptyState, PageHeader, Pill, SpringButton } from "@/components/ui";

interface Props {
  peers: TsPeer[];
  selfNode: TsPeer | null;
  version?: string;
  pingMap: Record<string, number | null>;
  onSelect: (ip: string) => void;
  onConnect: (peer: TsPeer, profileId: string) => void;
  onAddManual: () => void;
  onRemoveManual: (ip: string, name: string) => void;
}

/** 全部设备网格。卡片只保留决策所需的四个事实：名字、链路、IP、可用操作。 */
export function AllDevicesGrid({
  peers,
  selfNode,
  version,
  pingMap,
  onSelect,
  onConnect,
  onAddManual,
  onRemoveManual,
}: Props) {
  const [query, setQuery] = useState("");
  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase();
    if (!q) return peers;
    return peers.filter(
      (p) =>
        p.hostname.toLowerCase().includes(q) ||
        p.ip4.includes(q) ||
        p.os.toLowerCase().includes(q)
    );
  }, [peers, query]);

  return (
    <div className="mx-auto max-w-[880px] space-y-5">
      <PageHeader
        title="全部设备"
        actions={
          <>
            <div className="relative">
              <Search
                className="pointer-events-none absolute left-2.5 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-ink-400"
                strokeWidth={2}
              />
              <input
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                placeholder="搜索"
                className="h-8 w-40 rounded-control bg-chrome-100 pl-8 pr-2.5 text-body text-ink-900 placeholder:text-ink-300 focus:bg-white"
              />
            </div>
            <SpringButton variant="secondary" onClick={onAddManual}>
              <Plus className="h-3.5 w-3.5" strokeWidth={2} />
              添加
            </SpringButton>
          </>
        }
      />

      {selfNode && (
        <Card className="flex items-center gap-3 px-3.5 py-3">
          <span className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg bg-chrome-100 text-ink-500">
            <Monitor className="h-4 w-4" strokeWidth={2} />
          </span>
          <span className="min-w-0 flex-1">
            <span className="flex items-center gap-2">
              <span className="truncate text-body font-medium text-ink-900">
                {selfNode.hostname}
              </span>
              <Pill tone="brand">本机</Pill>
            </span>
            <span className="block truncate font-mono text-caption text-ink-400 tabular-nums">
              {selfNode.ip4}
            </span>
          </span>
          {version && <span className="text-caption text-ink-400">{version}</span>}
        </Card>
      )}

      {filtered.length === 0 ? (
        <EmptyState title="没有匹配的设备" />
      ) : (
        <div className="grid grid-cols-1 gap-3 md:grid-cols-2">
          {filtered.map((peer) => {
            const latency = pingMap[peer.ip4] ?? peer.latency_ms;
            return (
              <div
                key={peer.id}
                onClick={() => onSelect(peer.ip4)}
                role="button"
                tabIndex={0}
                onKeyDown={(e) => {
                  if (e.key === "Enter" || e.key === " ") {
                    e.preventDefault();
                    onSelect(peer.ip4);
                  }
                }}
                className="group cursor-pointer rounded-group bg-white p-4 shadow-card transition-shadow hover:shadow-floating"
              >
                <div className="flex items-start justify-between gap-2">
                  <div className="min-w-0">
                    <div className="flex items-center gap-2">
                      <h3 className="truncate text-heading text-ink-900">
                        {peer.hostname}
                      </h3>
                      {peer.rhinelink?.trusted && <Pill tone="green">已互信</Pill>}
                    </div>
                    <p className="mt-0.5 truncate font-mono text-caption text-ink-400 tabular-nums">
                      {peer.ip4}
                      {peer.rhinelink?.gpu_name ? ` · ${peer.rhinelink.gpu_name}` : ""}
                    </p>
                  </div>
                  <LatencyBadge
                    online={peer.online}
                    link={peer.link}
                    latencyMs={latency}
                  />
                </div>

                <div
                  className="mt-4 flex items-center gap-2"
                  onClick={(e) => e.stopPropagation()}
                >
                  <SpringButton
                    variant="primary"
                    size="sm"
                    className="flex-1"
                    disabled={!peer.online}
                    onClick={() => onConnect(peer, "office")}
                  >
                    办公
                  </SpringButton>
                  <SpringButton
                    variant="secondary"
                    size="sm"
                    className="flex-1"
                    disabled={!peer.online}
                    onClick={() => onConnect(peer, "game")}
                  >
                    游戏
                  </SpringButton>
                  {peer.id.startsWith("manual-") && (
                    <SpringButton
                      variant="ghost"
                      size="sm"
                      onClick={() => onRemoveManual(peer.ip4, peer.hostname)}
                      className="text-system-red"
                    >
                      移除
                    </SpringButton>
                  )}
                </div>
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}
