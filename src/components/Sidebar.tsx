import { useLocation, useNavigate } from "react-router-dom";
import {
  Activity,
  FolderSync,
  Globe,
  LayoutGrid,
  RefreshCw,
  Server,
  Settings,
  Sliders,
} from "lucide-react";
import { motion } from "motion/react";
import { clsx } from "clsx";
import { useAppStore } from "@/stores/appStore";
import { SPRING_SNAPPY, motionTransition } from "@/components/ui";

function BrandMark() {
  return (
    <svg viewBox="0 0 28 28" className="h-[18px] w-[18px] shrink-0" aria-hidden="true">
      <defs>
        <linearGradient id="rl-sb-a" x1="0" y1="0" x2="1" y2="1">
          <stop offset="0%" stopColor="#38BDF8" />
          <stop offset="100%" stopColor="#2563EB" />
        </linearGradient>
        <linearGradient id="rl-sb-b" x1="0" y1="1" x2="1" y2="0">
          <stop offset="0%" stopColor="#1D4ED8" />
          <stop offset="100%" stopColor="#60A5FA" />
        </linearGradient>
      </defs>
      <polygon points="3,7 14,3 14,15 5,19" fill="url(#rl-sb-a)" />
      <polygon points="14,13 25,9 23,21 14,25" fill="url(#rl-sb-b)" />
    </svg>
  );
}

/** 静态分组小标 —— 取消手风琴：分组本身不需交互，不该有开关 */
function GroupLabel({ children }: { children: string }) {
  return (
    <div className="px-3 pb-1 pt-4 text-caption font-medium uppercase tracking-[0.04em] text-ink-400">
      {children}
    </div>
  );
}

/** 侧栏条目：选中态用 layoutId 连续滑动，而非硬切 */
function Item({
  active,
  onClick,
  icon,
  label,
  trailing,
}: {
  active: boolean;
  onClick: () => void;
  icon?: React.ReactNode;
  label: string;
  trailing?: React.ReactNode;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      className={clsx(
        "press relative flex h-8 w-full items-center gap-2 rounded-control px-2 text-left text-body",
        active ? "font-medium text-ink-900" : "text-ink-700 hover:bg-black/[0.04]"
      )}
    >
      {active && (
        <motion.span
          layoutId="sidebar-selection"
          transition={motionTransition(SPRING_SNAPPY)}
          className="absolute inset-0 rounded-control bg-white shadow-control"
        />
      )}
      {icon && <span className="relative z-10 flex h-4 w-4 shrink-0 items-center justify-center text-ink-500">{icon}</span>}
      <span className="relative z-10 min-w-0 flex-1 truncate">{label}</span>
      {trailing && <span className="relative z-10 shrink-0">{trailing}</span>}
    </button>
  );
}

export function Sidebar() {
  const location = useLocation();
  const navigate = useNavigate();
  const {
    config,
    tailscale,
    easytierStatus,
    hostInfo,
    pendingTrusts,
    selectedDeviceIp,
    devicesViewMode,
    loadingDevices,
    selectDevice,
    setDevicesViewMode,
    refreshDevices,
  } = useAppStore();

  const peers = tailscale?.peers ?? [];
  const selfNode = tailscale?.self_node;
  const isDevicesRoute = location.pathname === "/";
  const networkMode = config?.network_mode ?? "easytier";
  const netOnline =
    networkMode === "easytier"
      ? Boolean(easytierStatus?.running || tailscale?.logged_in)
      : Boolean(tailscale?.logged_in);

  const netIp =
    networkMode === "easytier"
      ? easytierStatus?.virtual_ipv4 ||
        (selfNode?.ip4 && selfNode.ip4 !== "0.0.0.0" ? selfNode.ip4 : null)
      : networkMode === "direct"
      ? null
      : selfNode?.ip4 ?? null;

  const netLabel =
    networkMode === "direct"
      ? "局域网"
      : netIp ?? (netOnline ? "已连接" : "未连接");

  const selectPeer = (ip: string) => {
    selectDevice(ip);
    if (!isDevicesRoute) navigate("/");
  };

  const selectAll = () => {
    setDevicesViewMode("all");
    if (!isDevicesRoute) navigate("/");
  };

  const navItems = [
    { to: "/network", label: "组网", icon: Globe, dot: netOnline },
    { to: "/profiles", label: "预设", icon: Sliders, dot: null },
    { to: "/transfer", label: "传输", icon: FolderSync, dot: null },
    { to: "/diagnostics", label: "诊断", icon: Activity, dot: null },
  ];

  return (
    <aside className="material-sidebar flex w-[216px] shrink-0 select-none flex-col border-r border-black/[0.06] text-ink-700">
      {/* 品牌 + 刷新：空白区支持拖拽窗口 */}
      <div
        data-tauri-drag-region
        className="flex h-11 shrink-0 items-center justify-between px-3"
      >
        <button
          type="button"
          onClick={() => navigate("/")}
          className="press flex items-center gap-2 rounded-control px-1 py-1"
        >
          <BrandMark />
          <span className="text-body font-semibold tracking-[-0.01em] text-ink-900">
            RhineLink
          </span>
        </button>
        <div data-tauri-drag-region className="h-full flex-1" />
        <button
          type="button"
          onClick={() => refreshDevices()}
          disabled={loadingDevices}
          aria-label="刷新设备"
          title="刷新设备"
          className="press flex h-6 w-6 items-center justify-center rounded-control text-ink-500 hover:bg-black/[0.05] hover:text-ink-900 disabled:opacity-40"
        >
          <RefreshCw
            className={clsx("h-3.5 w-3.5", loadingDevices && "animate-spin")}
            strokeWidth={2}
          />
        </button>
      </div>

      <nav className="min-h-0 flex-1 overflow-y-auto px-2 pb-2">
        <GroupLabel>设备</GroupLabel>
        {peers.length === 0 ? (
          <p className="px-3 py-1.5 text-caption text-ink-400">暂无在线设备</p>
        ) : (
          peers.map((peer) => {
            const active =
              isDevicesRoute && devicesViewMode === "detail" && selectedDeviceIp === peer.ip4;
            return (
              <Item
                key={peer.id}
                active={active}
                onClick={() => selectPeer(peer.ip4)}
                icon={
                  <span
                    className={clsx(
                      "h-2 w-2 rounded-full",
                      peer.online ? "bg-system-green" : "bg-chrome-400"
                    )}
                  />
                }
                label={peer.hostname}
                trailing={
                  peer.online && peer.latency_ms != null ? (
                    <span className="text-caption text-ink-400 tabular-nums">
                      {peer.latency_ms}ms
                    </span>
                  ) : null
                }
              />
            );
          })
        )}
        <Item
          active={isDevicesRoute && devicesViewMode === "all"}
          onClick={selectAll}
          icon={<LayoutGrid className="h-3.5 w-3.5" strokeWidth={2} />}
          label="全部设备"
        />

        <GroupLabel>工具</GroupLabel>
        {navItems.map(({ to, label, icon: Icon, dot }) => (
          <Item
            key={to}
            active={location.pathname === to}
            onClick={() => navigate(to)}
            icon={<Icon className="h-3.5 w-3.5" strokeWidth={2} />}
            label={label}
            trailing={
              dot === null ? undefined : (
                <span
                  className={clsx(
                    "h-1.5 w-1.5 rounded-full",
                    dot ? "bg-system-green" : "bg-chrome-400"
                  )}
                />
              )
            }
          />
        ))}

        <GroupLabel>本机</GroupLabel>
        <Item
          active={location.pathname === "/host"}
          onClick={() => navigate("/host")}
          icon={<Server className="h-3.5 w-3.5" strokeWidth={2} />}
          label="被控端"
          trailing={
            <span className="flex items-center gap-1.5">
              {pendingTrusts.length > 0 && (
                <span className="flex h-4 min-w-[16px] items-center justify-center rounded-pill bg-system-red px-1 text-[10px] font-semibold text-white tabular-nums">
                  {pendingTrusts.length}
                </span>
              )}
              <span
                className={clsx(
                  "h-1.5 w-1.5 rounded-full",
                  hostInfo?.agent_running ? "bg-system-green" : "bg-chrome-400"
                )}
                title={hostInfo?.agent_running ? "运行中" : "已停止"}
              />
            </span>
          }
        />
        <Item
          active={location.pathname === "/settings"}
          onClick={() => navigate("/settings")}
          icon={<Settings className="h-3.5 w-3.5" strokeWidth={2} />}
          label="设置"
        />
      </nav>

      {/* 底部状态胶囊：点击直达组网页，只显示 绿点 + IP */}
      <div className="shrink-0 px-2 pb-3 pt-1">
        <button
          type="button"
          onClick={() => navigate("/network")}
          title="管理虚拟组网"
          className="press flex h-8 w-full items-center gap-2 rounded-control px-2 text-left hover:bg-black/[0.04]"
        >
          <span
            className={clsx(
              "h-2 w-2 shrink-0 rounded-full",
              netOnline ? "bg-system-green" : "bg-system-amber"
            )}
          />
          <span className="min-w-0 flex-1 truncate font-mono text-caption text-ink-500 tabular-nums">
            {netLabel}
          </span>
        </button>
      </div>
    </aside>
  );
}
