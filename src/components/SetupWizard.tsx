import { useEffect, useState } from "react";
import {
  AlertTriangle,
  CheckCircle2,
  Download,
  PackageCheck,
  RefreshCw,
  ShieldCheck,
  Sparkles,
  X,
} from "lucide-react";
import {
  api,
  type AppRole,
  type NetworkMode,
  type RuntimeComponent,
} from "@/api/tauri";
import { useAppStore } from "@/stores/appStore";

export function SetupWizard() {
  const {
    showWizard,
    setShowWizard,
    tools,
    config,
    hostInfo,
    runtimeProgress,
    refreshTools,
    refreshHostInfo,
    saveConfig,
    pushToast,
  } = useAppStore();

  const [roles, setRoles] = useState<AppRole[]>(["host", "client"]);
  const [networkMode, setNetworkMode] = useState<NetworkMode>("easytier");
  const [mirror, setMirror] = useState("");
  const [busyKey, setBusyKey] = useState<string | null>(null);

  useEffect(() => {
    if (!showWizard || !config) return;
    setRoles(config.role.length > 0 ? config.role : ["host", "client"]);
    setNetworkMode(config.network_mode ?? "easytier");
    setMirror(config.github_mirror ?? "");
  }, [showWizard, config]);

  if (!showWizard) return null;

  const toolEntries: Array<{
    component: RuntimeComponent;
    label: string;
    note: string;
    info: NonNullable<typeof tools>["tailscale"];
  }> = tools
    ? [
        ...(networkMode === "easytier"
          ? [
              {
                component: "easytier" as RuntimeComponent,
                label: "EasyTier（免装 P2P 组网）",
                note: "随包内置绿色版，无需安装 Tailscale、免注册账号，退出即清理网卡",
                info: tools.easytier,
              },
            ]
          : networkMode === "tailscale"
          ? [
              {
                component: "tailscale" as RuntimeComponent,
                label: "Tailscale（可选内网穿透）",
                note: "官方稳定版 MSI + SHA-256 校验，安装网卡驱动需确认一次 UAC",
                info: tools.tailscale,
              },
            ]
          : []),
        {
          component: "moonlight",
          label: "Moonlight（控制端）",
          note: "随包内置便携版，免安装零权限要求",
          info: tools.moonlight,
        },
        {
          component: "sunshine",
          label: "Sunshine（被控端）",
          note: "随包内置便携版可用户态运行；需要虚拟手柄时可再装服务版 MSI",
          info: tools.sunshine,
        },
      ]
    : [];

  const missingCount = toolEntries.filter((t) => !t.info.found).length;
  const recommendedGpu =
    hostInfo?.gpus.find((g) => g.recommended)?.name ??
    config?.host.adapter_name ??
    "";

  const toggleRole = (r: AppRole) => {
    setRoles((prev) =>
      prev.includes(r)
        ? prev.length > 1
          ? prev.filter((x) => x !== r)
          : prev
        : [...prev, r]
    );
  };

  const handleInstallAllMissing = async () => {
    setBusyKey("all");
    try {
      const done = await api.installAllMissingRuntimes(mirror || undefined);
      await refreshTools();
      await refreshHostInfo();
      pushToast(
        "success",
        done.length > 0
          ? `已自动部署: ${done.join("、")}`
          : "所有必需组件均已就绪"
      );
    } catch (err) {
      pushToast("error", `自动配置失败: ${String(err)}`);
    } finally {
      setBusyKey(null);
    }
  };

  const handleInstallOne = async (comp: RuntimeComponent, label: string) => {
    setBusyKey(comp);
    try {
      const receipt = await api.installRuntimeComponent(
        comp,
        mirror || undefined
      );
      await refreshTools();
      await refreshHostInfo();
      pushToast("success", `${label} ${receipt.version} 安装并校验完成`);
    } catch (err) {
      pushToast("error", `${label} 安装失败: ${String(err)}`);
    } finally {
      setBusyKey(null);
    }
  };

  const handleInitSunshine = async () => {
    setBusyKey("init-sunshine");
    try {
      const res = await api.initSunshine(recommendedGpu, "", true);
      pushToast(
        "success",
        `Sunshine 初始化完成（锁定显卡 ${recommendedGpu || "自动"}，同步 ${res.synced_apps.length} 个应用）`
      );
    } catch (err) {
      pushToast("error", `Sunshine 初始化失败: ${String(err)}`);
    } finally {
      setBusyKey(null);
    }
  };

  const handleFinish = async () => {
    if (config) {
      const ok = await saveConfig({
        ...config,
        role: roles,
        network_mode: networkMode,
        github_mirror: mirror.trim(),
        onboarding_completed: true,
        host: {
          ...config.host,
          enabled: roles.includes("host"),
          adapter_name: config.host.adapter_name || recommendedGpu,
        },
      });
      if (!ok) return;
    }
    setShowWizard(false);
  };

  return (
    <div className="fixed inset-0 z-40 flex items-center justify-center bg-ink-900/35 p-4 backdrop-blur-[2px]">
      <div className="max-h-[90vh] w-full max-w-2xl overflow-y-auto rounded-2xl border border-chrome-200 bg-white p-6 shadow-popover">
        <div className="flex items-start justify-between border-b border-chrome-200 pb-4">
          <div className="flex items-center gap-3">
            <div className="flex h-9 w-9 items-center justify-center rounded-xl bg-brand-50 text-brand-600">
              <Sparkles className="h-5 w-5" strokeWidth={1.75} />
            </div>
            <div>
              <h2 className="text-base font-semibold text-ink-900">
                RhineLink 运行环境引导
              </h2>
              <p className="mt-0.5 text-xs text-ink-500">
                优先使用随包内置离线组件，缺失或需升级时自动拉取官方版并校验 SHA-256
              </p>
            </div>
          </div>
          <button
            type="button"
            onClick={() => setShowWizard(false)}
            className="rounded-lg p-1 text-ink-400 transition hover:bg-chrome-100 hover:text-ink-700"
            aria-label="关闭向导"
          >
            <X className="h-4 w-4" strokeWidth={1.75} />
          </button>
        </div>

        {/* Status banner */}
        <div className="mt-4 flex flex-wrap items-center justify-between gap-3 rounded-xl border border-brand-100 bg-brand-50/70 px-4 py-3">
          <div className="flex items-center gap-3">
            <PackageCheck
              className="h-5 w-5 shrink-0 text-brand-600"
              strokeWidth={1.75}
            />
            <div className="text-xs">
              <div className="font-semibold text-ink-900">
                {missingCount > 0
                  ? `检测到 ${missingCount} 个缺失组件，可一键全自动配置`
                  : "三件套运行环境已全部就绪"}
              </div>
              <div className="mt-0.5 text-[11px] text-ink-500">
                Moonlight 与 Sunshine 支持便携零安装运行，所有在线更新均强制校验官方 SHA-256
              </div>
            </div>
          </div>
          {missingCount > 0 && (
            <button
              type="button"
              disabled={busyKey !== null}
              onClick={handleInstallAllMissing}
              className="inline-flex shrink-0 items-center gap-1.5 rounded-xl bg-brand-600 px-3.5 py-2 text-xs font-semibold text-white transition hover:bg-brand-700 disabled:opacity-50"
            >
              <Download className="h-3.5 w-3.5" strokeWidth={1.75} />
              {busyKey === "all" ? "正在部署..." : "一键配置全部缺失环境"}
            </button>
          )}
        </div>

        {/* Optional GitHub acceleration mirror */}
        <div className="mt-3 flex flex-wrap items-center gap-2 rounded-xl border border-chrome-200 bg-chrome-50 px-3.5 py-2 text-xs">
          <ShieldCheck
            className="h-3.5 w-3.5 shrink-0 text-emerald-600"
            strokeWidth={1.75}
          />
          <span className="text-ink-500">GitHub 加速镜像（可选）：</span>
          <input
            value={mirror}
            onChange={(e) => setMirror(e.target.value)}
            placeholder="留空直连 GitHub；网络较慢时可填 HTTPS 镜像前缀"
            className="min-w-[220px] flex-1 rounded-lg border border-chrome-200 bg-white px-2.5 py-1 font-mono text-[11px] text-ink-900 focus:border-brand-500 focus:outline-none"
          />
        </div>

        {/* Step 0: Network Engine Selector */}
        <div className="mt-4">
          <div className="mb-2 text-xs font-semibold text-ink-700">
            组网模式选择（默认免安装 Tailscale）
          </div>
          <div className="grid grid-cols-3 gap-2">
            {(
              [
                { id: "easytier" as NetworkMode, title: "EasyTier 绿色版", sub: "免装免账号跨公网" },
                { id: "direct" as NetworkMode, title: "局域网直连", sub: "零驱动零 UAC" },
                { id: "tailscale" as NetworkMode, title: "Tailscale 兼容", sub: "使用已有 Tailnet" },
              ] as const
            ).map((opt) => (
              <button
                key={opt.id}
                type="button"
                onClick={() => setNetworkMode(opt.id)}
                className={`rounded-xl border px-3 py-2 text-left transition ${
                  networkMode === opt.id
                    ? "border-brand-500 bg-brand-50/70"
                    : "border-chrome-200 bg-white hover:border-chrome-300"
                }`}
              >
                <div className="text-xs font-semibold text-ink-900">{opt.title}</div>
                <div className="mt-0.5 text-[10px] text-ink-500">{opt.sub}</div>
              </button>
            ))}
          </div>
        </div>

        {/* Step 1: 3-piece toolchain check */}
        <div className="mt-5">
          <div className="mb-2.5 flex items-center justify-between">
            <span className="text-xs font-semibold text-ink-700">
              1. 运行环境检测
            </span>
            <button
              type="button"
              onClick={() => refreshTools()}
              className="inline-flex items-center gap-1 text-xs font-medium text-brand-600 hover:text-brand-700"
            >
              <RefreshCw className="h-3 w-3" strokeWidth={1.75} />
              重新检测
            </button>
          </div>
          <div className="space-y-2">
            {toolEntries.map(({ component, label, note, info }) => {
              const prog = runtimeProgress[component];
              const isBusy =
                busyKey === component ||
                (busyKey === "all" && !info.found) ||
                (prog && prog.stage !== "done" && prog.stage !== "error");

              return (
                <div
                  key={component}
                  className="rounded-xl border border-chrome-200 bg-chrome-50/70 px-4 py-3"
                >
                  <div className="flex items-center justify-between gap-3">
                    <div className="flex min-w-0 items-center gap-2.5">
                      {info.found ? (
                        <CheckCircle2
                          className="h-4 w-4 shrink-0 text-emerald-600"
                          strokeWidth={1.75}
                        />
                      ) : (
                        <AlertTriangle
                          className="h-4 w-4 shrink-0 text-amber-500"
                          strokeWidth={1.75}
                        />
                      )}
                      <div className="min-w-0">
                        <div className="flex flex-wrap items-center gap-2 text-sm font-medium text-ink-900">
                          <span>{label}</span>
                          {info.found && (
                            <span
                              className={`rounded-full px-2 py-0.5 text-[10px] font-medium ${
                                info.source === "bundled_runtime"
                                  ? "bg-brand-50 text-brand-700"
                                  : info.managed
                                  ? "bg-sky-50 text-sky-700"
                                  : "bg-emerald-50 text-emerald-700"
                              }`}
                            >
                              {info.source === "bundled_runtime"
                                ? "内置离线版"
                                : info.managed
                                ? "内置托管"
                                : "系统已装"}
                            </span>
                          )}
                        </div>
                        <div className="mt-0.5 truncate font-mono text-[11px] text-ink-500">
                          {info.path ?? note}
                        </div>
                      </div>
                    </div>

                    <button
                      type="button"
                      disabled={busyKey !== null}
                      onClick={() => handleInstallOne(component, label)}
                      className={`inline-flex shrink-0 items-center gap-1.5 rounded-lg px-3 py-1.5 text-xs font-medium transition disabled:opacity-50 ${
                        info.found
                          ? "border border-chrome-300 bg-white text-ink-700 hover:border-brand-500 hover:text-brand-600"
                          : "bg-brand-600 text-white hover:bg-brand-700"
                      }`}
                    >
                      <Download className="h-3.5 w-3.5" strokeWidth={1.75} />
                      {isBusy
                        ? "处理中..."
                        : info.found
                        ? component === "tailscale"
                          ? "重装官方版"
                          : "拉取最新托管版"
                        : "一键安装"}
                    </button>
                  </div>

                  {prog && (
                    <div className="mt-2.5 border-t border-chrome-200 pt-2 text-[11px]">
                      <div className="flex items-center justify-between text-ink-700">
                        <span>{prog.message}</span>
                        <span className="font-mono font-medium text-brand-600 tabular-nums">
                          {prog.percent.toFixed(0)}%
                        </span>
                      </div>
                      <div className="mt-1 h-1.5 overflow-hidden rounded-full bg-chrome-200">
                        <div
                          className={`h-full transition-all ${
                            prog.stage === "error"
                              ? "bg-rose-500"
                              : prog.stage === "done"
                              ? "bg-emerald-500"
                              : "bg-brand-500"
                          }`}
                          style={{
                            width: `${Math.min(100, Math.max(4, prog.percent))}%`,
                          }}
                        />
                      </div>
                    </div>
                  )}
                </div>
              );
            })}
          </div>
        </div>

        {/* Step 2: Role selection */}
        <div className="mt-5">
          <div className="mb-2.5 text-xs font-semibold text-ink-700">
            2. 选择本机角色（支持双开）
          </div>
          <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
            {(
              [
                {
                  id: "client" as AppRole,
                  title: "控制端 (Client)",
                  desc: "通过 Moonlight 远程连接其他电脑，支持场景预设与剪贴板/文件同步",
                },
                {
                  id: "host" as AppRole,
                  title: "被控端 (Host)",
                  desc: "开启 :47100 控制通道与 Sunshine 管理，被其他互信设备访问",
                },
              ] as const
            ).map((item) => {
              const active = roles.includes(item.id);
              return (
                <button
                  key={item.id}
                  type="button"
                  onClick={() => toggleRole(item.id)}
                  className={`rounded-xl border p-3.5 text-left transition ${
                    active
                      ? "border-brand-500 bg-brand-50/70"
                      : "border-chrome-200 bg-white hover:border-chrome-300"
                  }`}
                >
                  <div className="flex items-center justify-between">
                    <span className="text-sm font-semibold text-ink-900">
                      {item.title}
                    </span>
                    <span
                      className={`h-4 w-4 rounded-full border-2 ${
                        active
                          ? "border-brand-600 bg-brand-600"
                          : "border-chrome-300 bg-white"
                      }`}
                    />
                  </div>
                  <div className="mt-1 text-xs leading-relaxed text-ink-500">
                    {item.desc}
                  </div>
                </button>
              );
            })}
          </div>
        </div>

        {/* Step 3: Optional Sunshine init */}
        {roles.includes("host") && tools?.sunshine.found && (
          <div className="mt-5 flex flex-wrap items-center justify-between gap-3 rounded-xl border border-emerald-200 bg-emerald-50/70 px-4 py-3">
            <div>
              <div className="text-xs font-semibold text-ink-900">
                3. 一键初始化 Sunshine（推荐）
              </div>
              <div className="mt-0.5 text-[11px] text-ink-500">
                自动写入安全凭据、锁定物理显卡{" "}
                <span className="font-mono font-medium text-emerald-700">
                  {recommendedGpu || "自动"}
                </span>
                、收紧防火墙并同步 RL·Desktop / RL·Game 应用
              </div>
            </div>
            <button
              type="button"
              disabled={busyKey !== null}
              onClick={handleInitSunshine}
              className="shrink-0 rounded-lg bg-emerald-600 px-3.5 py-1.5 text-xs font-semibold text-white transition hover:bg-emerald-700 disabled:opacity-50"
            >
              {busyKey === "init-sunshine" ? "初始化中..." : "一键初始化"}
            </button>
          </div>
        )}

        <div className="mt-6 flex justify-end gap-2.5 border-t border-chrome-200 pt-4">
          <button
            type="button"
            onClick={handleFinish}
            className="rounded-xl bg-brand-600 px-5 py-2 text-xs font-semibold text-white transition hover:bg-brand-700"
          >
            完成并进入 RhineLink
          </button>
        </div>
      </div>
    </div>
  );
}
