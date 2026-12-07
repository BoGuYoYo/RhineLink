import { useEffect, useRef, useState } from "react";
import { CheckCircle2, AlertTriangle, Download } from "lucide-react";
import {
  api,
  type AppRole,
  type NetworkMode,
  type RuntimeComponent,
} from "@/api/tauri";
import { useAppStore } from "@/stores/appStore";
import {
  InsetGroup,
  SegmentedControl,
  SettingRow,
  SheetModal,
  SpringButton,
  Switch,
  type SegmentOption,
} from "@/components/ui";

const MODE_OPTIONS: ReadonlyArray<SegmentOption<NetworkMode>> = [
  { value: "easytier", label: "EasyTier" },
  { value: "direct", label: "局域网" },
  { value: "tailscale", label: "Tailscale" },
];

type Step = "mode" | "env";
const STEPS: Step[] = ["mode", "env"];

/**
 * 引导向导：2 步聚焦 Sheet。
 * ① 选模式与角色 → ② 环境就绪检查 → 完成。
 * GitHub 镜像折叠进第二步底部的小入口。
 */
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

  const [step, setStep] = useState<Step>("mode");
  const [roles, setRoles] = useState<AppRole[]>(["host", "client"]);
  const [networkMode, setNetworkMode] = useState<NetworkMode>("easytier");
  const [mirror, setMirror] = useState("");
  const [showMirror, setShowMirror] = useState(false);
  const [busyKey, setBusyKey] = useState<string | null>(null);
  const wasOpenRef = useRef(false);

  // 仅在弹窗由关闭转为打开时初始化步骤与草稿，防止后台 config://updated 把第 2 步踢回第 1 步
  useEffect(() => {
    const justOpened = showWizard && !wasOpenRef.current;
    wasOpenRef.current = showWizard;
    if (!justOpened) return;
    setStep("mode");
    setShowMirror(false);
    if (config) {
      setRoles(config.role.length > 0 ? config.role : ["host", "client"]);
      setNetworkMode(config.network_mode ?? "easytier");
      setMirror(config.github_mirror ?? "");
    }
  }, [showWizard, config]);

  const toolEntries: Array<{
    component: RuntimeComponent;
    label: string;
    info: NonNullable<typeof tools>["tailscale"];
  }> = tools
    ? [
        ...(networkMode === "easytier"
          ? [
              {
                component: "easytier" as RuntimeComponent,
                label: "EasyTier",
                info: tools.easytier,
              },
            ]
          : networkMode === "tailscale"
          ? [
              {
                component: "tailscale" as RuntimeComponent,
                label: "Tailscale",
                info: tools.tailscale,
              },
            ]
          : []),
        { component: "moonlight", label: "Moonlight", info: tools.moonlight },
        { component: "sunshine", label: "Sunshine", info: tools.sunshine },
      ]
    : [];

  const missingCount = toolEntries.filter((t) => !t.info.found).length;
  const recommendedGpu =
    hostInfo?.gpus.find((g) => g.recommended)?.name ?? config?.host.adapter_name ?? "";

  const toggleRole = (r: AppRole) =>
    setRoles((prev) =>
      prev.includes(r)
        ? prev.length > 1
          ? prev.filter((x) => x !== r)
          : prev
        : [...prev, r]
    );

  const handleInstallAllMissing = async () => {
    setBusyKey("all");
    try {
      const done = await api.installAllMissingRuntimes(mirror || undefined);
      await refreshTools();
      await refreshHostInfo();
      pushToast("success", done.length > 0 ? `已部署 ${done.length} 个组件` : "已全部就绪");
    } catch (err) {
      pushToast("error", String(err));
    } finally {
      setBusyKey(null);
    }
  };

  const handleInstallOne = async (comp: RuntimeComponent, label: string) => {
    setBusyKey(comp);
    try {
      await api.installRuntimeComponent(comp, mirror || undefined);
      await refreshTools();
      await refreshHostInfo();
      pushToast("success", `${label} 已就绪`);
    } catch (err) {
      pushToast("error", String(err));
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
    <SheetModal
      open={showWizard}
      onClose={() => setShowWizard(false)}
      title={step === "mode" ? "开始使用" : "环境检查"}
      footer={
        step === "mode" ? (
          <SpringButton variant="primary" onClick={() => setStep("env")}>
            下一步
          </SpringButton>
        ) : (
          <>
            <SpringButton variant="secondary" onClick={() => setStep("mode")}>
              上一步
            </SpringButton>
            <SpringButton variant="primary" onClick={handleFinish}>
              完成
            </SpringButton>
          </>
        )
      }
    >
      {/* 步骤指示：两格即可，不做完整导航 */}
      <div className="mb-4 flex gap-1.5">
        {STEPS.map((s, i) => (
          <span
            key={s}
            className={`h-1 flex-1 rounded-pill ${
              STEPS.indexOf(step) >= i ? "bg-brand-600" : "bg-chrome-300"
            }`}
          />
        ))}
      </div>

      {step === "mode" ? (
        <div className="space-y-5">
          <InsetGroup title="组网方式">
            <div className="p-3">
              <SegmentedControl
                options={MODE_OPTIONS}
                value={networkMode}
                onChange={setNetworkMode}
                className="w-full"
                ariaLabel="组网方式"
              />
            </div>
          </InsetGroup>

          <InsetGroup title="本机角色">
            <SettingRow label="控制端" hint="远程连接其他电脑">
              <Switch
                checked={roles.includes("client")}
                onChange={() => toggleRole("client")}
              />
            </SettingRow>
            <SettingRow label="被控端" hint="被其他设备访问">
              <Switch
                checked={roles.includes("host")}
                onChange={() => toggleRole("host")}
              />
            </SettingRow>
          </InsetGroup>
        </div>
      ) : (
        <div className="space-y-4">
          {missingCount > 0 && (
            <div className="flex items-center gap-3 rounded-group bg-brand-50 px-4 py-3">
              <span className="min-w-0 flex-1 text-body text-brand-700">
                {missingCount} 个组件待安装
              </span>
              <SpringButton
                variant="primary"
                size="sm"
                disabled={busyKey !== null}
                onClick={handleInstallAllMissing}
              >
                <Download className="h-3 w-3" strokeWidth={2} />
                {busyKey === "all" ? "部署中" : "全部安装"}
              </SpringButton>
            </div>
          )}

          <InsetGroup>
            {toolEntries.map(({ component, label, info }) => {
              const prog = runtimeProgress[component];
              const isBusy =
                busyKey === component ||
                (busyKey === "all" && !info.found) ||
                (prog && prog.stage !== "done" && prog.stage !== "error");
              return (
                <div key={component} className="px-3.5 py-2.5">
                  <div className="flex items-center gap-2.5">
                    {info.found ? (
                      <CheckCircle2
                        className="h-4 w-4 shrink-0 text-system-green"
                        strokeWidth={2}
                      />
                    ) : (
                      <AlertTriangle
                        className="h-4 w-4 shrink-0 text-system-amber"
                        strokeWidth={2}
                      />
                    )}
                    <span className="min-w-0 flex-1">
                      <span className="block truncate text-body text-ink-900">
                        {label}
                      </span>
                      <span className="block truncate font-mono text-caption text-ink-400">
                        {info.found ? "已就绪" : "未安装"}
                      </span>
                    </span>
                    <SpringButton
                      variant={info.found ? "secondary" : "primary"}
                      size="sm"
                      disabled={busyKey !== null}
                      onClick={() => handleInstallOne(component, label)}
                    >
                      {isBusy ? "处理中" : info.found ? "更新" : "安装"}
                    </SpringButton>
                  </div>
                  {prog && (
                    <div className="mt-2 space-y-1">
                      <div className="flex justify-between text-caption text-ink-500">
                        <span>{prog.message}</span>
                        <span className="font-mono tabular-nums">
                          {prog.percent.toFixed(0)}%
                        </span>
                      </div>
                      <div className="h-1 overflow-hidden rounded-pill bg-chrome-200">
                        <div
                          className={`h-full transition-[width] duration-200 ${
                            prog.stage === "error"
                              ? "bg-system-red"
                              : prog.stage === "done"
                              ? "bg-system-green"
                              : "bg-brand-600"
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
          </InsetGroup>

          {/* GitHub 镜像折叠为小入口 */}
          <div className="flex justify-end">
            <button
              type="button"
              onClick={() => setShowMirror((v) => !v)}
              className="press text-caption text-ink-400 hover:text-ink-700"
            >
              {showMirror ? "收起镜像设置" : "下载慢？设置镜像"}
            </button>
          </div>
          {showMirror && (
            <InsetGroup>
              <SettingRow label="GitHub 镜像" hint="仅 HTTPS，留空直连">
                <input
                  value={mirror}
                  onChange={(e) => setMirror(e.target.value)}
                  className="h-8 w-44 rounded-control bg-chrome-100 px-2.5 font-mono text-body text-ink-900 focus:bg-white"
                />
              </SettingRow>
            </InsetGroup>
          )}
        </div>
      )}
    </SheetModal>
  );
}
