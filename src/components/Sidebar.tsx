import { NavLink } from "react-router-dom";
import {
  Activity,
  FolderSync,
  Monitor,
  Server,
  Settings,
  Sliders,
  Sparkles,
} from "lucide-react";
import { useAppStore } from "@/stores/appStore";

const NAV_ITEMS = [
  { to: "/", label: "设备总览", icon: Monitor },
  { to: "/profiles", label: "场景预设", icon: Sliders },
  { to: "/host", label: "被控端 Host", icon: Server },
  { to: "/transfer", label: "文件传输", icon: FolderSync },
  { to: "/diagnostics", label: "一键诊断", icon: Activity },
  { to: "/settings", label: "系统设置", icon: Settings },
];

export function Sidebar() {
  const { tailscale, hostInfo, setShowWizard } = useAppStore();
  const selfNode = tailscale?.self_node;

  return (
    <aside className="flex w-60 shrink-0 flex-col border-r border-obsidian-700/70 bg-obsidian-900/95">
      {/* Brand header */}
      <div className="flex items-center gap-3 border-b border-obsidian-700/60 px-5 py-4">
        <div className="flex h-9 w-9 items-center justify-center rounded-lg border border-rhine-cyan/40 bg-obsidian-950 shadow-inner">
          <div className="h-4 w-4 rotate-45 border-2 border-rhine-amber bg-rhine-cyan/30" />
        </div>
        <div>
          <div className="text-sm font-semibold tracking-wide text-slate-100">
            RHINELINK
          </div>
          <div className="text-[11px] text-slate-400">办公 · 游戏串流编排</div>
        </div>
      </div>

      {/* Navigation */}
      <nav className="flex-1 space-y-1 px-3 py-4">
        {NAV_ITEMS.map(({ to, label, icon: Icon }) => (
          <NavLink
            key={to}
            to={to}
            end={to === "/"}
            className={({ isActive }) =>
              `flex items-center gap-3 rounded-lg px-3 py-2.5 text-sm font-medium transition-colors ${
                isActive
                  ? "border border-rhine-amber/30 bg-rhine-amber/10 text-rhine-gold"
                  : "border border-transparent text-slate-300 hover:bg-obsidian-800/80 hover:text-slate-100"
              }`
            }
          >
            <Icon className="h-4 w-4 shrink-0" />
            <span>{label}</span>
          </NavLink>
        ))}
      </nav>

      {/* Live Telemetry Footer */}
      <div className="space-y-2 border-t border-obsidian-700/60 p-3 text-xs">
        <div className="rounded-lg border border-obsidian-700/70 bg-obsidian-950/80 p-3">
          <div className="flex items-center justify-between text-[11px] text-slate-400">
            <span>Tailscale 本机</span>
            <span
              className={`h-2 w-2 rounded-full ${
                tailscale?.logged_in ? "bg-rhine-emerald" : "bg-rhine-rose"
              }`}
            />
          </div>
          <div className="mt-1 truncate font-mono text-xs text-slate-100">
            {selfNode?.ip4 ?? "未连接"}
          </div>
          <div className="mt-0.5 truncate text-[11px] text-slate-400">
            {selfNode?.hostname ?? "等待 Tailscale 启动"}
          </div>

          <div className="mt-2.5 flex items-center justify-between border-t border-obsidian-800 pt-2 text-[11px]">
            <span className="text-slate-400">Host Agent</span>
            <span
              className={
                hostInfo?.agent_running
                  ? "font-mono text-rhine-cyan"
                  : "text-slate-500"
              }
            >
              {hostInfo?.agent_running ? ":47100 运行中" : "已停止"}
            </span>
          </div>
        </div>

        <button
          type="button"
          onClick={() => setShowWizard(true)}
          className="flex w-full items-center justify-center gap-1.5 rounded-lg border border-obsidian-700 bg-obsidian-850 px-3 py-2 text-xs text-slate-300 transition hover:border-rhine-amber/40 hover:text-rhine-gold"
        >
          <Sparkles className="h-3.5 w-3.5" />
          环境引导向导
        </button>
      </div>
    </aside>
  );
}
