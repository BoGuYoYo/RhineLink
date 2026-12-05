import { useState } from "react";
import { NavLink, useLocation, useNavigate } from "react-router-dom";
import {
  Activity,
  ChevronDown,
  ChevronUp,
  FolderSync,
  Globe,
  LayoutGrid,
  Monitor,
  Server,
  Settings,
  Sliders,
  Wrench,
} from "lucide-react";
import { useAppStore } from "@/stores/appStore";

function WindowsDeviceIcon({ online }: { online: boolean }) {
  return (
    <span
      className={`relative flex h-5 w-5 shrink-0 items-center justify-center rounded-[5px] ${
        online ? "bg-brand-50 text-brand-500" : "bg-chrome-200 text-ink-400"
      }`}
    >
      <svg
        viewBox="0 0 16 16"
        className="h-3.5 w-3.5 fill-current"
        aria-hidden="true"
      >
        <rect x="2" y="2" width="5.2" height="5.2" rx="0.8" />
        <rect x="8.8" y="2" width="5.2" height="5.2" rx="0.8" />
        <rect x="2" y="8.8" width="5.2" height="5.2" rx="0.8" />
        <rect x="8.8" y="8.8" width="5.2" height="5.2" rx="0.8" />
      </svg>
      <span
        className={`absolute -bottom-0.5 -right-0.5 h-2 w-2 rounded-full border-[1.5px] border-chrome-100 ${
          online ? "bg-emerald-500" : "bg-ink-400/60"
        }`}
      />
    </span>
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
    selectedDeviceIp,
    devicesViewMode,
    selectDevice,
    setDevicesViewMode,
  } = useAppStore();

  const [devicesOpen, setDevicesOpen] = useState(true);
  const [toolsOpen, setToolsOpen] = useState(true);
  const [hostOpen, setHostOpen] = useState(true);

  const peers = tailscale?.peers ?? [];
  const selfNode = tailscale?.self_node;
  const isDevicesRoute = location.pathname === "/";
  const networkMode = config?.network_mode ?? "easytier";
  const netOnline =
    networkMode === "easytier"
      ? Boolean(easytierStatus?.running || tailscale?.logged_in)
      : Boolean(tailscale?.logged_in);

  const footerIpLabel =
    networkMode === "easytier"
      ? easytierStatus?.virtual_ipv4 ||
        (selfNode?.ip4 && selfNode.ip4 !== "0.0.0.0" ? selfNode.ip4 : null) ||
        (easytierStatus?.running ? "EasyTier 分配中..." : "EasyTier 未连接")
      : networkMode === "direct"
      ? "局域网直连模式"
      : selfNode?.ip4 ?? "Tailscale 未连接";

  const handleSelectPeer = (ip: string) => {
    selectDevice(ip);
    if (!isDevicesRoute) {
      navigate("/");
    }
  };

  const handleSelectAllDevices = () => {
    setDevicesViewMode("all");
    if (!isDevicesRoute) {
      navigate("/");
    }
  };

  return (
    <aside className="flex w-[228px] shrink-0 select-none flex-col bg-chrome-100 text-ink-700">
      <div className="flex-1 overflow-y-auto px-2.5 pb-4 pt-2">
        {/* Section 1: 我的设备 */}
        <div>
          <button
            type="button"
            onClick={() => setDevicesOpen((v) => !v)}
            className="flex w-full items-center justify-between rounded-lg px-2.5 py-2 text-[13px] font-medium text-ink-900 transition hover:bg-chrome-200/70"
          >
            <span className="flex items-center gap-2">
              <Monitor className="h-4 w-4 text-ink-700" strokeWidth={1.75} />
              <span>我的设备</span>
            </span>
            {devicesOpen ? (
              <ChevronUp className="h-3.5 w-3.5 text-ink-400" strokeWidth={1.75} />
            ) : (
              <ChevronDown
                className="h-3.5 w-3.5 text-ink-400"
                strokeWidth={1.75}
              />
            )}
          </button>

          {devicesOpen && (
            <div className="mt-0.5 space-y-0.5">
              {peers.length === 0 ? (
                <div className="px-8 py-2 text-xs text-ink-400">
                  暂无在线组网设备
                </div>
              ) : (
                peers.map((peer) => {
                  const active =
                    isDevicesRoute &&
                    devicesViewMode === "detail" &&
                    selectedDeviceIp === peer.ip4;
                  return (
                    <button
                      key={peer.id}
                      type="button"
                      onClick={() => handleSelectPeer(peer.ip4)}
                      className={`group relative flex w-full items-center gap-2.5 rounded-lg py-2 pl-7 pr-3 text-left text-[13px] transition ${
                        active
                          ? "bg-[#E7ECF3] font-medium text-ink-900"
                          : "text-ink-700 hover:bg-chrome-200/70 hover:text-ink-900"
                      }`}
                    >
                      {active && (
                        <span className="absolute left-0 top-1/2 h-4 w-[3px] -translate-y-1/2 rounded-r-full bg-brand-600" />
                      )}
                      <WindowsDeviceIcon online={peer.online} />
                      <span className="min-w-0 flex-1 truncate">
                        {peer.hostname}
                      </span>
                    </button>
                  );
                })
              )}

              <button
                type="button"
                onClick={handleSelectAllDevices}
                className={`relative mt-1 flex w-full items-center gap-2.5 rounded-lg py-2 pl-7 pr-3 text-left text-[13px] transition ${
                  isDevicesRoute && devicesViewMode === "all"
                    ? "bg-[#E7ECF3] font-medium text-ink-900"
                    : "text-ink-700 hover:bg-chrome-200/70 hover:text-ink-900"
                }`}
              >
                {isDevicesRoute && devicesViewMode === "all" && (
                  <span className="absolute left-0 top-1/2 h-4 w-[3px] -translate-y-1/2 rounded-r-full bg-brand-600" />
                )}
                <span className="flex h-5 w-5 shrink-0 items-center justify-center rounded-[5px] bg-brand-50 text-brand-600">
                  <LayoutGrid className="h-3.5 w-3.5" strokeWidth={1.75} />
                </span>
                <span>全部设备</span>
              </button>
            </div>
          )}
        </div>

        {/* Section 2: 串流与工具 */}
        <div className="mt-3">
          <button
            type="button"
            onClick={() => setToolsOpen((v) => !v)}
            className="flex w-full items-center justify-between rounded-lg px-2.5 py-2 text-[13px] font-medium text-ink-900 transition hover:bg-chrome-200/70"
          >
            <span className="flex items-center gap-2">
              <Wrench className="h-4 w-4 text-ink-700" strokeWidth={1.75} />
              <span>串流与工具</span>
            </span>
            {toolsOpen ? (
              <ChevronUp className="h-3.5 w-3.5 text-ink-400" strokeWidth={1.75} />
            ) : (
              <ChevronDown
                className="h-3.5 w-3.5 text-ink-400"
                strokeWidth={1.75}
              />
            )}
          </button>

          {toolsOpen && (
            <div className="mt-0.5 space-y-0.5">
              {[
                {
                  to: "/network",
                  label: "虚拟组网",
                  icon: Globe,
                  dot: netOnline,
                },
                { to: "/profiles", label: "场景预设", icon: Sliders, dot: null },
                {
                  to: "/transfer",
                  label: "文件传输",
                  icon: FolderSync,
                  dot: null,
                },
                {
                  to: "/diagnostics",
                  label: "链路诊断",
                  icon: Activity,
                  dot: null,
                },
              ].map(({ to, label, icon: Icon, dot }) => (
                <NavLink
                  key={to}
                  to={to}
                  className={({ isActive }) =>
                    `relative flex items-center justify-between gap-2 rounded-lg py-2 pl-7 pr-3 text-[13px] transition ${
                      isActive
                        ? "bg-[#E7ECF3] font-medium text-ink-900"
                        : "text-ink-700 hover:bg-chrome-200/70 hover:text-ink-900"
                    }`
                  }
                >
                  {({ isActive }) => (
                    <>
                      {isActive && (
                        <span className="absolute left-0 top-1/2 h-4 w-[3px] -translate-y-1/2 rounded-r-full bg-brand-600" />
                      )}
                      <span className="flex items-center gap-2.5">
                        <span
                          className={`flex h-5 w-5 shrink-0 items-center justify-center rounded-[5px] ${
                            isActive
                              ? "bg-brand-600 text-white"
                              : "bg-brand-50 text-brand-600"
                          }`}
                        >
                          <Icon className="h-3.5 w-3.5" strokeWidth={1.75} />
                        </span>
                        <span>{label}</span>
                      </span>
                      {dot !== null && (
                        <span
                          className={`h-2 w-2 rounded-full ${
                            dot ? "bg-emerald-500" : "bg-chrome-400"
                          }`}
                        />
                      )}
                    </>
                  )}
                </NavLink>
              ))}
            </div>
          )}
        </div>

        {/* Section 3: 本机主机 */}
        <div className="mt-3">
          <button
            type="button"
            onClick={() => setHostOpen((v) => !v)}
            className="flex w-full items-center justify-between rounded-lg px-2.5 py-2 text-[13px] font-medium text-ink-900 transition hover:bg-chrome-200/70"
          >
            <span className="flex items-center gap-2">
              <Server className="h-4 w-4 text-ink-700" strokeWidth={1.75} />
              <span>本机主机</span>
            </span>
            {hostOpen ? (
              <ChevronUp className="h-3.5 w-3.5 text-ink-400" strokeWidth={1.75} />
            ) : (
              <ChevronDown
                className="h-3.5 w-3.5 text-ink-400"
                strokeWidth={1.75}
              />
            )}
          </button>

          {hostOpen && (
            <div className="mt-0.5 space-y-0.5">
              <NavLink
                to="/host"
                className={({ isActive }) =>
                  `relative flex items-center justify-between gap-2 rounded-lg py-2 pl-7 pr-3 text-[13px] transition ${
                    isActive
                      ? "bg-[#E7ECF3] font-medium text-ink-900"
                      : "text-ink-700 hover:bg-chrome-200/70 hover:text-ink-900"
                  }`
                }
              >
                {({ isActive }) => (
                  <>
                    {isActive && (
                      <span className="absolute left-0 top-1/2 h-4 w-[3px] -translate-y-1/2 rounded-r-full bg-brand-600" />
                    )}
                    <span className="flex items-center gap-2.5">
                      <span
                        className={`flex h-5 w-5 shrink-0 items-center justify-center rounded-[5px] ${
                          isActive
                            ? "bg-brand-600 text-white"
                            : "bg-brand-50 text-brand-600"
                        }`}
                      >
                        <Server className="h-3.5 w-3.5" strokeWidth={1.75} />
                      </span>
                      <span>被控端 Host</span>
                    </span>
                    <span
                      className={`h-2 w-2 rounded-full ${
                        hostInfo?.agent_running
                          ? "bg-emerald-500"
                          : "bg-chrome-400"
                      }`}
                      title={
                        hostInfo?.agent_running
                          ? "Host Agent 运行中"
                          : "Host Agent 已停止"
                      }
                    />
                  </>
                )}
              </NavLink>
            </div>
          )}
        </div>
      </div>

      {/* Bottom pinned footer matching reference */}
      <div className="border-t border-chrome-200/90 px-2.5 py-2.5">
        <button
          type="button"
          onClick={() => navigate("/network")}
          className="mb-1.5 flex w-full items-center justify-between rounded-lg px-2.5 py-1 text-left text-[11px] text-ink-500 transition hover:bg-chrome-200/70 hover:text-ink-900"
          title="点击管理虚拟组网状态"
        >
          <span className="truncate font-mono">{footerIpLabel}</span>
          <span
            className={`h-1.5 w-1.5 shrink-0 rounded-full ${
              netOnline ? "bg-emerald-500" : "bg-amber-400"
            }`}
          />
        </button>

        <NavLink
          to="/settings"
          className={({ isActive }) =>
            `relative flex items-center gap-2.5 rounded-lg px-2.5 py-2 text-[13px] transition ${
              isActive
                ? "bg-[#E7ECF3] font-medium text-ink-900"
                : "text-ink-700 hover:bg-chrome-200/70 hover:text-ink-900"
            }`
          }
        >
          {({ isActive }) => (
            <>
              {isActive && (
                <span className="absolute left-0 top-1/2 h-4 w-[3px] -translate-y-1/2 rounded-r-full bg-brand-600" />
              )}
              <Settings className="h-4 w-4 text-ink-700" strokeWidth={1.75} />
              <span>设置</span>
            </>
          )}
        </NavLink>
      </div>
    </aside>
  );
}
