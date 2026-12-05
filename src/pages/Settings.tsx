import { useEffect, useState } from "react";
import {
  disable as disableAutostart,
  enable as enableAutostart,
} from "@tauri-apps/plugin-autostart";
import {
  Copy,
  Download,
  PackageCheck,
  RefreshCw,
  Save,
  ShieldCheck,
  Trash2,
} from "lucide-react";
import {
  api,
  isTauriRuntime,
  type AppConfig,
  type RuntimeComponent,
  type RuntimeComponentStatus,
} from "@/api/tauri";
import { useAppStore } from "@/stores/appStore";

const ACL_TEMPLATE = `{
  "grants": [
    {
      "src": ["autogroup:member"],
      "dst": ["tag:rl-host"],
      "ip": [
        "tcp:47100",
        "tcp:47984",
        "tcp:47989",
        "tcp:48010",
        "udp:47998-48000"
      ]
    }
  ]
}`;

export function Settings() {
  const { config, runtimeProgress, saveConfig, refreshTools, pushToast } =
    useAppStore();
  const [draft, setDraft] = useState<AppConfig | null>(config);
  const [runtimeDir, setRuntimeDir] = useState("");
  const [runtimes, setRuntimes] = useState<RuntimeComponentStatus[]>([]);
  const [checkingUpdates, setCheckingUpdates] = useState(false);
  const [busyComp, setBusyComp] = useState<string | null>(null);

  useEffect(() => {
    setDraft(config);
  }, [config]);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    api.getRuntimeDir().then(setRuntimeDir).catch(() => {});
    api.getRuntimeStatuses(false).then(setRuntimes).catch(() => {});
  }, []);

  if (!draft) {
    return (
      <div className="mx-auto max-w-4xl py-16 text-center text-xs text-ink-500">
        正在加载配置...
      </div>
    );
  }

  const handleCheckRuntimeUpdates = async () => {
    setCheckingUpdates(true);
    try {
      const list = await api.getRuntimeStatuses(true);
      setRuntimes(list);
      pushToast("info", "已刷新官方最新版本信息");
    } catch (err) {
      pushToast("error", `检查版本失败: ${String(err)}`);
    } finally {
      setCheckingUpdates(false);
    }
  };

  const handleInstallRuntime = async (comp: RuntimeComponent) => {
    setBusyComp(comp);
    try {
      const receipt = await api.installRuntimeComponent(
        comp,
        draft.github_mirror || undefined
      );
      await refreshTools();
      const updatedCfg = await api.getConfig();
      setDraft(updatedCfg);
      const list = await api.getRuntimeStatuses(false);
      setRuntimes(list);
      pushToast(
        "success",
        `已下载并校验 ${receipt.asset_name} (${receipt.version})`
      );
    } catch (err) {
      pushToast("error", String(err));
    } finally {
      setBusyComp(null);
    }
  };

  const handleRemoveRuntime = async (comp: RuntimeComponent) => {
    setBusyComp(comp);
    try {
      await api.removeRuntimeComponent(comp);
      await refreshTools();
      const updatedCfg = await api.getConfig();
      setDraft(updatedCfg);
      const list = await api.getRuntimeStatuses(false);
      setRuntimes(list);
      pushToast("info", "已移除该托管更新版，已回退内置离线版或系统安装版");
    } catch (err) {
      pushToast("error", String(err));
    } finally {
      setBusyComp(null);
    }
  };

  const handleCopyAcl = async () => {
    try {
      await navigator.clipboard.writeText(ACL_TEMPLATE);
      pushToast("success", "ACL 模板已复制到剪贴板");
    } catch (err) {
      pushToast("error", `复制失败: ${String(err)}`);
    }
  };

  const handleSave = async () => {
    if (isTauriRuntime()) {
      try {
        if (draft.autostart) {
          await enableAutostart();
        } else {
          await disableAutostart();
        }
      } catch (err) {
        pushToast("warn", `更新开机自启失败: ${String(err)}`);
      }
    }
    await saveConfig(draft);
  };

  return (
    <div className="mx-auto max-w-4xl space-y-6">
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div>
          <h1 className="text-[20px] font-bold tracking-tight text-ink-900">
            系统设置
          </h1>
          <p className="mt-0.5 text-xs text-ink-500">
            开机自启、剪贴板策略、内置绿色运行环境与更新、开源许可信息
          </p>
        </div>

        <button
          type="button"
          onClick={handleSave}
          className="inline-flex items-center gap-1.5 rounded-xl bg-brand-600 px-4 py-2 text-xs font-semibold text-white transition hover:bg-brand-700"
        >
          <Save className="h-3.5 w-3.5" strokeWidth={1.75} />
          保存全部设置
        </button>
      </div>

      {/* General */}
      <div className="rounded-2xl border border-chrome-200 bg-white p-5 shadow-card">
        <h2 className="text-sm font-semibold text-ink-900">常规与办公增强</h2>
        <div className="mt-4 grid grid-cols-1 gap-4 md:grid-cols-2">
          <div>
            <label className="mb-1 block text-xs font-medium text-ink-700">
              剪贴板同步策略（仅串流期间生效）
            </label>
            <select
              value={draft.client.clipboard_sync}
              onChange={(e) =>
                setDraft({
                  ...draft,
                  client: { ...draft.client, clipboard_sync: e.target.value },
                })
              }
              className="w-full rounded-xl border border-chrome-300 bg-chrome-50 px-3 py-2 text-xs text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
            >
              <option value="both">双向同步（文本 + PNG 图片）</option>
              <option value="to_host">仅本机 → 被控端</option>
              <option value="from_host">仅被控端 → 本机</option>
              <option value="off">关闭剪贴板同步</option>
            </select>
          </div>

          <div>
            <label className="mb-1 block text-xs font-medium text-ink-700">
              默认连接预设
            </label>
            <select
              value={draft.client.default_profile}
              onChange={(e) =>
                setDraft({
                  ...draft,
                  client: { ...draft.client, default_profile: e.target.value },
                })
              }
              className="w-full rounded-xl border border-chrome-300 bg-chrome-50 px-3 py-2 text-xs text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
            >
              {draft.profile.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name}
                </option>
              ))}
            </select>
          </div>

          <div>
            <label className="mb-1 block text-xs font-medium text-ink-700">
              日志级别
            </label>
            <select
              value={draft.log_level}
              onChange={(e) =>
                setDraft({ ...draft, log_level: e.target.value })
              }
              className="w-full rounded-xl border border-chrome-300 bg-chrome-50 px-3 py-2 text-xs text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
            >
              <option value="error">error</option>
              <option value="warn">warn</option>
              <option value="info">info (推荐)</option>
              <option value="debug">debug</option>
            </select>
          </div>

          <div>
            <label className="mb-1 block text-xs font-medium text-ink-700">
              文件接收目录（被控端）
            </label>
            <input
              value={draft.host.download_dir}
              onChange={(e) =>
                setDraft({
                  ...draft,
                  host: { ...draft.host, download_dir: e.target.value },
                })
              }
              className="w-full rounded-xl border border-chrome-300 bg-chrome-50 px-3 py-2 font-mono text-xs text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
            />
          </div>
        </div>

        <div className="mt-4 flex flex-wrap items-center gap-6 border-t border-chrome-200 pt-4 text-xs text-ink-700">
          <label className="flex items-center gap-2">
            <input
              type="checkbox"
              checked={draft.autostart}
              onChange={(e) =>
                setDraft({ ...draft, autostart: e.target.checked })
              }
              className="accent-brand-600"
            />
            开机自动启动 RhineLink（常驻系统托盘）
          </label>
          <span className="text-ink-500">
            唤出热键：
            <code className="rounded bg-chrome-100 px-1.5 py-0.5 font-mono text-brand-700">
              {draft.hotkey}
            </code>
          </span>
        </div>
      </div>

      {/* Managed Runtime Manager */}
      <div className="rounded-2xl border border-chrome-200 bg-white p-5 shadow-card">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div className="flex items-center gap-2 text-sm font-semibold text-ink-900">
            <PackageCheck
              className="h-4 w-4 text-brand-600"
              strokeWidth={1.75}
            />
            内置离线环境与托管更新器
          </div>
          <button
            type="button"
            disabled={checkingUpdates}
            onClick={handleCheckRuntimeUpdates}
            className="inline-flex items-center gap-1 text-xs font-medium text-brand-600 hover:text-brand-700 disabled:opacity-50"
          >
            <RefreshCw
              className={`h-3 w-3 ${checkingUpdates ? "animate-spin" : ""}`}
              strokeWidth={1.75}
            />
            {checkingUpdates ? "检查官方源..." : "检查最新版本"}
          </button>
        </div>

        <p className="mt-1 text-xs text-ink-500">
          托管目录：
          <code className="font-mono text-ink-700">
            {runtimeDir || "%LOCALAPPDATA%\\RhineLink\\runtime"}
          </code>
          。所有在线更新均强制校验官方 SHA-256 指纹。
        </p>

        <div className="mt-3">
          <label className="mb-1 block text-xs font-medium text-ink-700">
            GitHub Releases 下载加速镜像前缀（可选，仅允许 HTTPS）
          </label>
          <input
            value={draft.github_mirror}
            onChange={(e) =>
              setDraft({ ...draft, github_mirror: e.target.value })
            }
            placeholder="留空直连 github.com；网络较慢时可填 HTTPS 镜像前缀"
            className="w-full rounded-xl border border-chrome-300 bg-chrome-50 px-3 py-2 font-mono text-xs text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
          />
        </div>

        {runtimes.length > 0 && (
          <div className="mt-4 space-y-2.5">
            {runtimes.map((rt) => {
              const prog = runtimeProgress[rt.component];
              return (
                <div
                  key={rt.component}
                  className="rounded-xl border border-chrome-200 bg-chrome-50/70 p-3.5 text-xs"
                >
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div className="min-w-0">
                      <div className="flex flex-wrap items-center gap-2 font-semibold text-ink-900">
                        <span>{rt.display_name}</span>
                        {rt.managed_installed && (
                          <span className="rounded-full bg-brand-50 px-2 py-0.5 font-mono text-[10px] font-medium text-brand-700">
                            托管 {rt.managed_version ?? "已安装"}
                          </span>
                        )}
                        {!rt.managed_installed && rt.bundled_installed && (
                          <span className="rounded-full bg-emerald-50 px-2 py-0.5 font-mono text-[10px] font-medium text-emerald-700">
                            内置离线 {rt.bundled_version ?? "就绪"}
                          </span>
                        )}
                        {rt.latest_version && (
                          <span className="font-mono text-[10px] font-normal text-ink-500">
                            官方最新 {rt.latest_version}
                          </span>
                        )}
                      </div>
                      <div className="mt-0.5 truncate font-mono text-[11px] text-ink-500">
                        {rt.managed_exe_path ??
                          (rt.component === "tailscale"
                            ? "Tailscale 依赖系统虚拟网卡驱动，支持离线或在线校验官方 MSI 安装"
                            : "尚未部署便携运行时，可一键下载并校验")}
                      </div>
                    </div>

                    <div className="flex items-center gap-2">
                      <button
                        type="button"
                        disabled={busyComp !== null}
                        onClick={() => handleInstallRuntime(rt.component)}
                        className="inline-flex items-center gap-1 rounded-lg border border-brand-200 bg-brand-50 px-3 py-1.5 text-xs font-medium text-brand-700 transition hover:bg-brand-100 disabled:opacity-50"
                      >
                        <Download className="h-3.5 w-3.5" strokeWidth={1.75} />
                        {busyComp === rt.component
                          ? "处理中..."
                          : rt.managed_installed || rt.bundled_installed
                          ? "在线更新/重装"
                          : "一键下载安装"}
                      </button>
                      {rt.component === "sunshine" && (
                        <button
                          type="button"
                          disabled={busyComp !== null}
                          onClick={() => handleInstallRuntime("sunshine_msi")}
                          className="rounded-lg border border-chrome-300 bg-white px-2.5 py-1.5 text-[11px] font-medium text-ink-700 transition hover:border-brand-500 hover:text-brand-600 disabled:opacity-50"
                          title="需要虚拟手柄驱动 (ViGEmBus) 或锁屏前串流时可安装官方 MSI 服务版"
                        >
                          安装服务版 MSI
                        </button>
                      )}
                      {rt.managed_installed && rt.component !== "tailscale" && (
                        <button
                          type="button"
                          disabled={busyComp !== null}
                          onClick={() => handleRemoveRuntime(rt.component)}
                          className="rounded-lg p-1.5 text-ink-400 transition hover:bg-rose-50 hover:text-rose-600"
                          title="移除托管更新版"
                        >
                          <Trash2 className="h-3.5 w-3.5" strokeWidth={1.75} />
                        </button>
                      )}
                    </div>
                  </div>

                  {prog && (
                    <div className="mt-2.5 border-t border-chrome-200 pt-2 text-[11px]">
                      <div className="flex justify-between text-ink-700">
                        <span>{prog.message}</span>
                        <span className="font-mono font-medium text-brand-600">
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
        )}
      </div>

      {/* Paths */}
      <div className="rounded-2xl border border-chrome-200 bg-white p-5 shadow-card">
        <div className="flex items-center justify-between">
          <h2 className="text-sm font-semibold text-ink-900">外部三件套路径</h2>
          <button
            type="button"
            onClick={() =>
              refreshTools().then(() => pushToast("info", "已重新探测路径"))
            }
            className="inline-flex items-center gap-1 text-xs font-medium text-brand-600 hover:text-brand-700"
          >
            <RefreshCw className="h-3 w-3" strokeWidth={1.75} />
            自动重新探测
          </button>
        </div>

        <div className="mt-4 space-y-3 text-xs">
          {(
            [
              ["easytier", "EasyTier 绿色核心 (easytier-core.exe)"],
              ["sunshine", "Sunshine (sunshine.exe)"],
              ["moonlight", "Moonlight (Moonlight.exe)"],
              ["tailscale", "Tailscale CLI (可选，tailscale.exe)"],
            ] as const
          ).map(([key, label]) => (
            <div key={key}>
              <label className="mb-1 block font-medium text-ink-700">
                {label}
              </label>
              <input
                value={draft.paths[key]}
                onChange={(e) =>
                  setDraft({
                    ...draft,
                    paths: { ...draft.paths, [key]: e.target.value },
                  })
                }
                placeholder="留空则按内置离线版、托管版与系统路径自动查找"
                className="w-full rounded-xl border border-chrome-300 bg-chrome-50 px-3 py-2 font-mono text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
              />
            </div>
          ))}
        </div>
      </div>

      {/* Security ACL template */}
      <div className="rounded-2xl border border-chrome-200 bg-white p-5 shadow-card">
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2 text-sm font-semibold text-ink-900">
            <ShieldCheck
              className="h-4 w-4 text-emerald-600"
              strokeWidth={1.75}
            />
            Tailscale ACL 推荐最小权限模板
          </div>
          <button
            type="button"
            onClick={handleCopyAcl}
            className="inline-flex items-center gap-1 text-xs font-medium text-brand-600 hover:text-brand-700"
          >
            <Copy className="h-3.5 w-3.5" strokeWidth={1.75} />
            复制 JSON
          </button>
        </div>
        <pre className="mt-3 overflow-x-auto rounded-xl border border-chrome-200 bg-chrome-50 p-3.5 font-mono text-[11px] text-ink-700">
          {ACL_TEMPLATE}
        </pre>
      </div>

      {/* About & GPLv3 compliance */}
      <div className="rounded-2xl border border-chrome-200 bg-chrome-50/70 p-5 text-xs text-ink-500">
        <h2 className="text-sm font-semibold text-ink-900">
          关于 RhineLink 与第三方许可
        </h2>
        <p className="mt-2 leading-relaxed">
          RhineLink 作为独立进程编排客户端，通过 CLI 与本机 API 调度{" "}
          <span className="font-medium text-ink-900">EasyTier (Apache-2.0 / Wintun)</span>、
          <span className="font-medium text-ink-900">Sunshine (GPLv3)</span>、
          <span className="font-medium text-ink-900">Moonlight Qt (GPLv3)</span>{" "}
          与可选的{" "}
          <span className="font-medium text-ink-900">
            Tailscale (BSD-3-Clause)
          </span>
          ，不修改也不静态链接其源码。完整第三方许可与源码地址见随包附带的{" "}
          <code className="rounded bg-white px-1.5 py-0.5 font-mono text-brand-700">
            bundled-runtime\THIRD_PARTY_LICENSES.md
          </code>
          。
        </p>
      </div>
    </div>
  );
}
