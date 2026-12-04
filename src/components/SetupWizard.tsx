import { useState } from "react";
import { CheckCircle2, Download, RefreshCw, Sparkles, X, AlertTriangle } from "lucide-react";
import { api, type AppRole } from "@/api/tauri";
import { useAppStore } from "@/stores/appStore";

export function SetupWizard() {
  const {
    showWizard,
    setShowWizard,
    tools,
    config,
    hostInfo,
    refreshTools,
    saveConfig,
    pushToast,
  } = useAppStore();

  const [roles, setRoles] = useState<AppRole[]>(config?.role ?? ["host", "client"]);
  const [busy, setBusy] = useState(false);

  if (!showWizard) return null;

  const toolList = tools
    ? [tools.tailscale, tools.sunshine, tools.moonlight]
    : [];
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

  const handleInitSunshine = async () => {
    setBusy(true);
    try {
      const res = await api.initSunshine(recommendedGpu, "", true);
      pushToast(
        "success",
        `Sunshine 初始化完成（锁定显卡 ${recommendedGpu || "自动"}，同步 ${res.synced_apps.length} 个应用）`
      );
    } catch (err) {
      pushToast("error", `Sunshine 初始化失败: ${String(err)}`);
    } finally {
      setBusy(false);
    }
  };

  const handleFinish = async () => {
    if (config) {
      await saveConfig({
        ...config,
        role: roles,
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
      <div className="w-full max-w-2xl rounded-xl border border-obsidian-600 bg-obsidian-900 p-6 shadow-2xl">
        <div className="flex items-start justify-between border-b border-obsidian-700 pb-4">
          <div className="flex items-center gap-2.5">
            <Sparkles className="h-5 w-5 text-rhine-amber" />
            <div>
              <h2 className="text-lg font-semibold text-slate-100">
                RhineLink 首次环境引导
              </h2>
              <p className="text-xs text-slate-400">
                检测 Tailscale + Sunshine + Moonlight 三件套并选择本机角色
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

        {/* Step 1: 3-piece toolchain check */}
        <div className="mt-4">
          <div className="mb-2 flex items-center justify-between">
            <span className="text-xs font-semibold uppercase tracking-wider text-slate-400">
              1. 外部依赖检测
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
            {toolList.map((tool) => (
              <div
                key={tool.name}
                className="flex items-center justify-between rounded-lg border border-obsidian-700 bg-obsidian-950/80 px-4 py-2.5"
              >
                <div className="flex items-center gap-2.5">
                  {tool.found ? (
                    <CheckCircle2 className="h-4 w-4 text-rhine-emerald" />
                  ) : (
                    <AlertTriangle className="h-4 w-4 text-rhine-amber" />
                  )}
                  <div>
                    <div className="text-sm font-medium text-slate-100">
                      {tool.name}
                    </div>
                    <div className="font-mono text-[11px] text-slate-400">
                      {tool.path ?? "未检测到（可使用 winget 一键安装）"}
                    </div>
                  </div>
                </div>

                {!tool.found && (
                  <button
                    type="button"
                    onClick={() =>
                      api
                        .installDependencyWinget(tool.winget_id)
                        .then(() =>
                          pushToast("info", `已启动 winget 安装 ${tool.name}`)
                        )
                        .catch((e) => pushToast("error", String(e)))
                    }
                    className="inline-flex items-center gap-1.5 rounded-md border border-rhine-amber/40 bg-rhine-amber/10 px-3 py-1.5 text-xs font-medium text-rhine-gold hover:bg-rhine-amber/20"
                  >
                    <Download className="h-3.5 w-3.5" />
                    winget 安装
                  </button>
                )}
              </div>
            ))}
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
              disabled={busy}
              onClick={handleInitSunshine}
              className="shrink-0 rounded-md bg-rhine-cyan px-3 py-1.5 text-xs font-semibold text-obsidian-950 hover:bg-sky-300 disabled:opacity-50"
            >
              {busy ? "初始化中..." : "一键初始化"}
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
