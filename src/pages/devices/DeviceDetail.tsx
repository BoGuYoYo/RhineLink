import { useEffect, useMemo, useState } from "react";
import { useNavigate } from "react-router-dom";
import {
  Activity,
  FolderSync,
  KeyRound,
  Lock,
  Moon,
  MoreVertical,
  Play,
  Plus,
  Power,
  RotateCw,
  ShieldCheck,
  SlidersHorizontal,
  Square,
  Tv,
} from "lucide-react";
import type { Profile, SunshineApp, TsPeer } from "@/api/tauri";
import { LatencyBadge } from "@/components/LatencyBadge";
import {
  Pill,
  SegmentedControl,
  SpringButton,
  Menu,
  MenuItem,
  MenuLabel,
  MenuSeparator,
  type SegmentOption,
} from "@/components/ui";

export type PowerAction = "lock" | "sleep" | "restart" | "shutdown";

interface Props {
  peer: TsPeer;
  latency: number | null | undefined;
  profiles: Profile[];
  defaultProfileId: string;
  remoteApps: SunshineApp[];
  loadingApps: boolean;
  isStreamingHere: boolean;
  onConnect: (profileId: string) => void;
  onLaunchApp: (appName: string) => void;
  onDisconnect: (quitRemote: boolean) => void;
  onPing: () => void;
  onRequestTrust: () => void;
  onStartPin: () => void;
  onWake: () => void;
  onPower: (action: PowerAction) => void;
  onAddQuick: () => void;
}

const PRESET_OPTIONS: ReadonlyArray<SegmentOption<string>> = [
  { value: "office", label: "办公" },
  { value: "game", label: "游戏" },
  { value: "weak", label: "弱网" },
];

/**
 * 设备详情。
 * 头部单行化；Hero 只留「一键直达」；底部工具栏精简为 4 个功能键。
 * 办公/游戏启动只出现一次（在分段胶囊里），不再与底部 Dock 重复。
 */
export function DeviceDetail({
  peer,
  latency,
  profiles,
  defaultProfileId,
  remoteApps,
  loadingApps,
  isStreamingHere,
  onConnect,
  onLaunchApp,
  onDisconnect,
  onPing,
  onRequestTrust,
  onStartPin,
  onWake,
  onPower,
  onAddQuick,
}: Props) {
  const navigate = useNavigate();
  const agent = peer.rhinelink;
  const isRelay = peer.online && peer.link.kind === "relay";

  const defaultPreset = PRESET_OPTIONS.some((o) => o.value === defaultProfileId)
    ? defaultProfileId
    : "office";
  const [selectedPreset, setSelectedPreset] = useState(defaultPreset);

  useEffect(() => {
    setSelectedPreset(defaultPreset);
  }, [defaultPreset]);

  const extraApps = useMemo(() => {
    const covered = new Set(profiles.map((p) => p.host_app.toLowerCase()));
    return remoteApps.filter((a) => !covered.has(a.name.toLowerCase()));
  }, [profiles, remoteApps]);

  const customProfiles = profiles.filter((p) => !p.builtin);

  return (
    <div className="mx-auto max-w-[880px] space-y-6">
      {/* 头部单行：名称 + 链路徽章 在左，互信态 + ⋮ 在右 */}
      <div className="flex items-center justify-between gap-3">
        <div className="flex min-w-0 items-center gap-2.5">
          <h1 className="truncate text-title text-ink-900">{peer.hostname}</h1>
          <LatencyBadge online={peer.online} link={peer.link} latencyMs={latency} />
        </div>

        <div className="flex shrink-0 items-center gap-2">
          {agent &&
            (agent.trusted ? (
              <Pill tone="green">已互信</Pill>
            ) : (
              <SpringButton variant="ghost" size="sm" onClick={onRequestTrust}>
                <KeyRound className="h-3.5 w-3.5" strokeWidth={2} />
                互信
              </SpringButton>
            ))}

          <Menu
            trigger={({ toggle }) => (
              <button
                type="button"
                onClick={toggle}
                aria-label="更多操作"
                className="press flex h-7 w-7 items-center justify-center rounded-control text-ink-500 hover:bg-black/[0.05] hover:text-ink-900"
              >
                <MoreVertical className="h-4 w-4" strokeWidth={2} />
              </button>
            )}
          >
            {(close) => (
              <>
                <MenuItem
                  icon={<Activity className="h-3.5 w-3.5" strokeWidth={2} />}
                  onSelect={() => {
                    close();
                    onPing();
                  }}
                >
                  测速
                </MenuItem>
                <MenuItem
                  icon={<SlidersHorizontal className="h-3.5 w-3.5" strokeWidth={2} />}
                  onSelect={() => {
                    close();
                    navigate(`/connect/${encodeURIComponent(peer.ip4)}`, {
                      state: { peer },
                    });
                  }}
                >
                  连接参数
                </MenuItem>
                <MenuItem
                  icon={<Power className="h-3.5 w-3.5" strokeWidth={2} />}
                  onSelect={() => {
                    close();
                    onWake();
                  }}
                >
                  远程唤醒
                </MenuItem>
                {peer.online && agent?.trusted && (
                  <>
                    <MenuSeparator />
                    <MenuLabel>电源</MenuLabel>
                    <MenuItem
                      icon={<Lock className="h-3.5 w-3.5" strokeWidth={2} />}
                      onSelect={() => {
                        close();
                        onPower("lock");
                      }}
                    >
                      锁屏
                    </MenuItem>
                    <MenuItem
                      icon={<Moon className="h-3.5 w-3.5" strokeWidth={2} />}
                      onSelect={() => {
                        close();
                        onPower("sleep");
                      }}
                    >
                      睡眠
                    </MenuItem>
                    <MenuItem
                      destructive
                      icon={<RotateCw className="h-3.5 w-3.5" strokeWidth={2} />}
                      onSelect={() => {
                        close();
                        onPower("restart");
                      }}
                    >
                      重启
                    </MenuItem>
                    <MenuItem
                      destructive
                      icon={<Power className="h-3.5 w-3.5" strokeWidth={2} />}
                      onSelect={() => {
                        close();
                        onPower("shutdown");
                      }}
                    >
                      关机
                    </MenuItem>
                  </>
                )}
              </>
            )}
          </Menu>
        </div>
      </div>

      {/* Hero：一行克制的硬件摘要 + 主操作（不加 overflow-hidden，避免遮挡 Dock 电源菜单） */}
      <div className="rounded-group bg-white shadow-card">
        <div className="flex items-center justify-between gap-3 px-5 pb-3 pt-4">
          <p className="min-w-0 truncate font-mono text-caption text-ink-400 tabular-nums">
            {agent?.gpu_name ? `${agent.gpu_name} · ` : ""}
            {peer.ip4}
          </p>
          {isRelay && (
            <button
              type="button"
              onClick={() => navigate("/diagnostics")}
              className="press shrink-0"
            >
              <Pill tone="amber">中继 · 诊断</Pill>
            </button>
          )}
        </div>

        <div className="px-5 pb-5">
          {isStreamingHere ? (
            <div className="flex flex-wrap items-center gap-2">
              <SpringButton variant="danger" size="lg" onClick={() => onDisconnect(false)}>
                <Square className="h-4 w-4" strokeWidth={2.25} />
                断开画面
              </SpringButton>
              <SpringButton variant="secondary" size="lg" onClick={() => onDisconnect(true)}>
                结束应用
              </SpringButton>
            </div>
          ) : peer.online ? (
            <div className="flex flex-wrap items-center gap-3">
              <SpringButton
                variant="primary"
                size="lg"
                onClick={() => onConnect(selectedPreset)}
              >
                <Play className="h-4 w-4 fill-current" strokeWidth={2} />
                开始控制
              </SpringButton>
              <SegmentedControl
                options={PRESET_OPTIONS}
                value={selectedPreset}
                onChange={setSelectedPreset}
                ariaLabel="场景预设"
              />
              {/* 互信入口已在头部右侧唯一呈现，Hero 仅在未配对时保留 PIN 配对 */}
              {!agent?.paired_with_client && (
                <SpringButton variant="secondary" onClick={onStartPin}>
                  <ShieldCheck className="h-3.5 w-3.5" strokeWidth={2} />
                  PIN 配对
                </SpringButton>
              )}
            </div>
          ) : (
            <div className="flex flex-wrap items-center gap-3">
              <SpringButton variant="primary" size="lg" onClick={onWake}>
                <Power className="h-4 w-4" strokeWidth={2} />
                远程唤醒
              </SpringButton>
              <span className="text-body text-ink-500">设备离线</span>
            </div>
          )}
        </div>

        {/* 底部工具栏：4 个纯净功能键；电源弹出菜单而非直接锁屏 */}
        <div className="grid grid-cols-4 divide-x divide-black/[0.06] border-t border-black/[0.06]">
          <DockButton
            icon={<FolderSync className="h-4 w-4" strokeWidth={2} />}
            label="传输"
            className="rounded-bl-group"
            onClick={() => navigate("/transfer", { state: { targetPeer: peer } })}
          />
          <DockButton
            icon={<Activity className="h-4 w-4" strokeWidth={2} />}
            label="测速"
            disabled={!peer.online}
            onClick={onPing}
          />
          <DockButton
            icon={<SlidersHorizontal className="h-4 w-4" strokeWidth={2} />}
            label="参数"
            onClick={() =>
              navigate(`/connect/${encodeURIComponent(peer.ip4)}`, { state: { peer } })
            }
          />
          {peer.online && agent?.trusted ? (
            <Menu
              align="end"
              className="flex"
              trigger={({ toggle }) => (
                <DockButton
                  icon={<Power className="h-4 w-4" strokeWidth={2} />}
                  label="电源"
                  className="w-full rounded-br-group"
                  onClick={toggle}
                />
              )}
            >
              {(close) => (
                <>
                  <MenuItem
                    icon={<Lock className="h-3.5 w-3.5" strokeWidth={2} />}
                    onSelect={() => {
                      close();
                      onPower("lock");
                    }}
                  >
                    锁屏
                  </MenuItem>
                  <MenuItem
                    icon={<Moon className="h-3.5 w-3.5" strokeWidth={2} />}
                    onSelect={() => {
                      close();
                      onPower("sleep");
                    }}
                  >
                    睡眠
                  </MenuItem>
                  <MenuSeparator />
                  <MenuItem
                    destructive
                    icon={<RotateCw className="h-3.5 w-3.5" strokeWidth={2} />}
                    onSelect={() => {
                      close();
                      onPower("restart");
                    }}
                  >
                    重启
                  </MenuItem>
                  <MenuItem
                    destructive
                    icon={<Power className="h-3.5 w-3.5" strokeWidth={2} />}
                    onSelect={() => {
                      close();
                      onPower("shutdown");
                    }}
                  >
                    关机
                  </MenuItem>
                </>
              )}
            </Menu>
          ) : (
            <DockButton
              icon={<Power className="h-4 w-4" strokeWidth={2} />}
              label="电源"
              className="rounded-br-group"
              disabled
              onClick={() => {}}
            />
          )}
        </div>
      </div>

      {/* 快速启动：仅自定义预设 + 远端额外应用 + 添加（不再重复内置预设） */}
      <section className="space-y-2.5">
        <h2 className="text-caption font-medium uppercase tracking-[0.04em] text-ink-400">
          快速启动
          {loadingApps && <span className="ml-2 normal-case text-ink-300">同步中…</span>}
        </h2>
        <div className="grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-4">
          {customProfiles.map((p) => (
            <LaunchTile
              key={p.id}
              icon={<Tv className="h-4 w-4" strokeWidth={2} />}
              name={p.name}
              meta={`${p.resolution === "native" ? "原生" : p.resolution} · ${p.fps}fps`}
              disabled={!peer.online}
              onClick={() => onConnect(p.id)}
            />
          ))}
          {extraApps.map((app) => (
            <LaunchTile
              key={app.name}
              icon={<Tv className="h-4 w-4" strokeWidth={2} />}
              name={app.name}
              meta="远端应用"
              disabled={!peer.online}
              onClick={() => onLaunchApp(app.name)}
            />
          ))}
          <button
            type="button"
            onClick={onAddQuick}
            className="press flex min-h-[76px] flex-col items-center justify-center gap-1.5 rounded-group border border-dashed border-chrome-300 text-ink-400 hover:border-brand-500 hover:text-brand-600"
          >
            <Plus className="h-4 w-4" strokeWidth={2} />
            <span className="text-caption">添加</span>
          </button>
        </div>
      </section>
    </div>
  );
}

function DockButton({
  icon,
  label,
  onClick,
  disabled,
  className,
}: {
  icon: React.ReactNode;
  label: string;
  onClick: () => void;
  disabled?: boolean;
  className?: string;
}) {
  return (
    <button
      type="button"
      disabled={disabled}
      onClick={onClick}
      className={`press flex h-11 items-center justify-center gap-2 text-body text-ink-700 hover:bg-chrome-100/60 hover:text-brand-600 disabled:cursor-not-allowed disabled:text-ink-300 disabled:hover:bg-transparent ${
        className ?? ""
      }`}
    >
      {icon}
      <span>{label}</span>
    </button>
  );
}

function LaunchTile({
  icon,
  name,
  meta,
  disabled,
  onClick,
}: {
  icon: React.ReactNode;
  name: string;
  meta: string;
  disabled?: boolean;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      disabled={disabled}
      onClick={onClick}
      className="press flex min-h-[76px] flex-col justify-between rounded-group bg-white p-3 text-left shadow-card hover:shadow-floating disabled:cursor-not-allowed disabled:opacity-50"
    >
      <span className="flex items-center gap-2">
        <span className="flex h-7 w-7 shrink-0 items-center justify-center rounded-lg bg-chrome-100 text-ink-500">
          {icon}
        </span>
        <span className="min-w-0 truncate text-body font-medium text-ink-900">
          {name}
        </span>
      </span>
      <span className="mt-2 truncate font-mono text-caption text-ink-400 tabular-nums">
        {meta}
      </span>
    </button>
  );
}
