import { useState } from "react";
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
import { api, type AppRole, type RuntimeComponent } from "@/api/tauri";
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

  const [roles, setRoles] = useState<AppRole[]>(config?.role ?? ["host", "client"]);
  const [mirror, setMirror] = useState(config?.github_mirror ?? "");
  const [busyKey, setBusyKey] = useState<string | null>(null);

  if (!showWizard) return null;

  const toolEntries: Array<{
    component: RuntimeComponent;
    label: string;
    note: string;
    info: NonNullable<typeof tools>["tailscale"];
  }> = tools
    ? [
        {
          component: "moonlight",
          label: "Moonlight（控制端）",
          note: "便携版免安装解压至软件私有目录，零权限要求",
          info: tools.moonlight,
        },
        {
          component: "sunshine",
          label: "Sunshine（被控端）",
          note: "便携版免安装可用户态运行；需要虚拟手柄时可再装 MSI",
          info: tools.sunshine,
        },
        {
          component: "tailscale",
          label: "Tailscale（内网穿透）",
          note: "拉取官方稳定版 MSI + SHA-256 校验，需确认一次 UAC",
          info: tools.tailscale,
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
      const receipt = await api.installRuntimeComponent(comp, mirror || undefined);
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
      await saveConfig({
        ...config,
        role: roles,
        github_mirror: mirror.trim(),
        onboarding_completed: true,
        host: {
          ...config.host,
          enabled: roles.includes("host"),
          adapter_name: config.host.adapter_name || recommendedGpu,
        },
      });
    }
    setShowWizard(false);
  };

  return (
    <div className="fixed inset-0 z-40 flex items-center justify-center bg-black/75 p-4 backdrop-blur-sm">
      <div className="max-h-[90vh] w-full max-w-2xl overflow-y-auto rounded-xl border border-obsidian-600 bg-obsidian-900 p-6 shadow-2xl">
        <div className="flex items-start justify-between border-b border-obsidian-700 pb-4">
          <div className="flex items-center gap-2.5">
            <Sparkles className="h-5 w-5 text-rhine-amber" />
            <div>
              <h2 className="text-lg font-semibold text-slate-100">
                RhineLink 一键运行环境引导
              </h2>
              <p className="text-xs text-slate-400">
                内置托管下载器自动拉取官方版本并做 SHA-256 校验，无需手动去官网分别下载
              </p>
            </div>
          </div>
          <button
            type="button"
            onClick={() => setShowWizard(false)}
            className="text-slate-400 hover:text-slate-200"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {/* One-click all-missing banner */}
        <div className="mt-4 flex flex-wrap items-center justify-between gap-3 rounded-lg border border-rhine-amber/35 bg-rhine-amber/10 px-4 py-3">
          <div className="flex items-center gap-2.5">
            <PackageCheck className="h-5 w-5 shrink-0 text-rhine-gold" />
            <div className="text-xs">
              <div className="font-semibold text-rhine-gold">
                {missingCount > 0
                  ? `检测到 ${missingCount} 个缺失组件，可一键全自动下载部署`
                  : "三件套运行环境已全部就绪"}
              </div>
              <div className="text-[11px] text-slate-300">
                Moonlight / Sunshine 便携版自动解压到私有目录；所有安装包均强制校验官方 SHA-256
              </div>
            </div>
          </div>
          {missingCount > 0 && (
            <button
              type="button"
              disabled={busyKey !== null}
              onClick={handleInstallAllMissing}
              className="inline-flex shrink-0 items-center gap-1.5 rounded-lg bg-rhine-amber px-3.5 py-2 text-xs font-semibold text-obsidian-950 hover:bg-rhine-gold disabled:opacity-50"
            >
              <Download className="h-3.5 w-3.5" />
              {busyKey === "all" ? "正在部署..." : "一键配置全部缺失环境"}
            </button>
          )}
        </div>

        {/* Optional GitHub acceleration mirror */}
        <div className="mt-3 flex flex-wrap items-center gap-2 rounded-lg border border-obsidian-800 bg-obsidian-950/70 px-3.5 py-2 text-xs">
          <ShieldCheck className="h-3.5 w-3.5 shrink-0 text-rhine-emerald" />
          <span className="text-slate-400">GitHub 下载镜像（可选）：</span>
          <input
            value={mirror}
            onChange={(e) => setMirror(e.target.value)}
            placeholder="留空直连 GitHub；如网络慢可填 HTTPS 镜像前缀"
            className="min-w-[220px] flex-1 rounded border border-obsidian-700 bg-obsidian-900 px-2.5 py-1 font-mono text-[11px] text-slate-200 focus:border-rhine-amber focus:outline-none"
          />
        </div>

        {/* Step 1: 3-piece toolchain check */}
        <div className="mt-4">
          <div className="mb-2 flex items-center justify-between">
            <span className="text-xs font-semibold uppercase tracking-wider text-slate-400">
              1. 托管与本地运行环境
            </span>
            <button
              type="button"
              onClick={() => refreshTools()}
              className="inline-flex items-center gap-1 text-xs text-rhine-cyan hover:underline"
            >
              <RefreshCw className="h-3 w-3" />
              重新检测
            </button>
          </div>
          <div className="space-y-2">
            {toolEntries.map(({ component, label, note, info }) => {
              const prog = runtimeProgress[component];
              const isBusy =
                busyKey === component ||
                (busyKey === "all" && !info.found) ||
                (prog &&
                  prog.stage !== "done" &&
                  prog.stage !== "error");

              return (
                <div
                  key={component}
                  className="rounded-lg border border-obsidian-700 bg-obsidian-950/80 px-4 py-2.5"
                >
                  <div className="flex items-center justify-between gap-3">
                    <div className="flex items-center gap-2.5">
                      {info.found ? (
                        <CheckCircle2 className="h-4 w-4 shrink-0 text-rhine-emerald" />
                      ) : (
                        <AlertTriangle className="h-4 w-4 shrink-0 text-rhine-amber" />
                      )}
                      <div>
                        <div className="flex items-center gap-2 text-sm font-medium text-slate-100">
                          <span>{label}</span>
                          {info.found && (
                            <span
                              className={`rounded px-1.5 py-0.5 text-[10px] font-medium ${
                                info.managed
                                  ? "bg-rhine-cyan/15 text-rhine-cyan"
                                  : "bg-rhine-emerald/15 text-rhine-emerald"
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
                        <div className="font-mono text-[11px] text-slate-400">
                          {info.path ?? note}
                        </div>
                      </div>
                    </div>

                    <button
                      type="button"
                      disabled={busyKey !== null}
                      onClick={() => handleInstallOne(component, label)}
                      className={`inline-flex shrink-0 items-center gap-1.5 rounded-md px-3 py-1.5 text-xs font-medium disabled:opacity-50 ${
                        info.found
                          ? "border border-obsidian-600 bg-obsidian-850 text-slate-300 hover:border-rhine-cyan/50 hover:text-rhine-cyan"
                          : "border border-rhine-amber/40 bg-rhine-amber/10 text-rhine-gold hover:bg-rhine-amber/20"
                      }`}
                    >
                      <Download className="h-3.5 w-3.5" />
                      {isBusy
                        ? "处理中..."
                        : info.found
                        ? component === "tailscale"
                          ? "重装官方版"
                          : "改用内置便携版"
                        : "内置一键安装"}
                    </button>
                  </div>

                  {prog && (
                    <div className="mt-2 border-t border-obsidian-800 pt-2 text-[11px]">
                      <div className="flex items-center justify-between text-slate-300">
                        <span>{prog.message}</span>
                        <span className="font-mono tabular-nums text-rhine-cyan">
                          {prog.percent.toFixed(0)}%
                        </span>
                      </div>
                      <div className="mt-1 h-1.5 overflow-hidden rounded-full bg-obsidian-800">
                        <div
                          className={`h-full transition-all ${
                            prog.stage === "error"
                              ? "bg-rhine-rose"
                              : prog.stage === "done"
                              ? "bg-rhine-emerald"
                              : "bg-rhine-amber"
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
          <div className="mb-2 text-xs font-semibold uppercase tracking-wider text-slate-400">
            2. 选择本机角色（可双开）
          </div>
          <div className="grid grid-cols-2 gap-3">
            {(
              [
                {
                  id: "client" as AppRole,
                  title: "控制端 (Client)",
                  desc: "通过 Moonlight 连接其他电脑，享受场景预设与剪贴板/文件同步",
                },
                {
                  id: "host" as AppRole,
                  title: "被控端 (Host)",
                  desc: "开启 :47100 控制通道与 Sunshine 管理，被其他设备远程访问",
                },
              ] as const
            ).map((item) => {
              const active = roles.includes(item.id);
              return (
                <button
                  key={item.id}
                  type="button"
                  onClick={() => toggleRole(item.id)}
                  className={`rounded-lg border p-3.5 text-left transition ${
                    active
                      ? "border-rhine-amber/60 bg-rhine-amber/10"
                      : "border-obsidian-700 bg-obsidian-950/60 hover:border-obsidian-600"
                  }`}
                >
                  <div className="text-sm font-semibold text-slate-100">
                    {item.title}
                  </div>
                  <div className="mt-1 text-xs text-slate-400">{item.desc}</div>
                </button>
              );
            })}
          </div>
        </div>

        {/* Step 3: Optional Sunshine init */}
        {roles.includes("host") && tools?.sunshine.found && (
          <div className="mt-5 flex items-center justify-between rounded-lg border border-rhine-cyan/30 bg-rhine-cyan/5 px-4 py-3">
            <div>
              <div className="text-xs font-semibold text-slate-100">
                3. 一键初始化 Sunshine（推荐）
              </div>
              <div className="mt-0.5 text-[11px] text-slate-400">
                自动写入安全凭据、锁定物理显卡{" "}
                <span className="font-mono text-rhine-cyan">
                  {recommendedGpu || "自动"}
                </span>
                、收紧防火墙并注册 RL·Desktop / RL·Game 应用
              </div>
            </div>
            <button
              type="button"
              disabled={busyKey !== null}
              onClick={handleInitSunshine}
              className="shrink-0 rounded-md bg-rhine-cyan px-3 py-1.5 text-xs font-semibold text-obsidian-950 hover:bg-sky-300 disabled:opacity-50"
            >
              {busyKey === "init-sunshine" ? "初始化中..." : "一键初始化"}
            </button>
          </div>
        )}

        <div className="mt-6 flex justify-end gap-2.5 border-t border-obsidian-700 pt-4">
          <button
            type="button"
            onClick={handleFinish}
            className="rounded-lg bg-rhine-amber px-5 py-2 text-xs font-semibold text-obsidian-950 hover:bg-rhine-gold"
          >
            完成并进入 RhineLink
          </button>
        </div>
      </div>
    </div>
  );
}
