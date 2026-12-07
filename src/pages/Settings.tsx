import { useEffect, useState } from "react";
import {
  disable as disableAutostart,
  enable as enableAutostart,
} from "@tauri-apps/plugin-autostart";
import { Copy, Download, RefreshCw, Trash2 } from "lucide-react";
import {
  api,
  isTauriRuntime,
  type AppConfig,
  type RuntimeComponent,
  type RuntimeComponentStatus,
} from "@/api/tauri";
import { useAppStore } from "@/stores/appStore";
import pkg from "../../package.json";
import {
  Disclosure,
  InsetGroup,
  PageHeader,
  Pill,
  SettingRow,
  SpringButton,
  Switch,
} from "@/components/ui";

const APP_VERSION = pkg.version;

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

const PATH_KEYS = [
  ["easytier", "EasyTier"],
  ["sunshine", "Sunshine"],
  ["moonlight", "Moonlight"],
  ["tailscale", "Tailscale"],
] as const;

export function Settings() {
  const { config, runtimeProgress, saveConfig, refreshTools, setShowWizard, pushToast } =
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
    return <div className="mx-auto max-w-[720px] py-16 text-center text-body text-ink-400">加载中…</div>;
  }

  const handleCheckRuntimeUpdates = async () => {
    setCheckingUpdates(true);
    try {
      setRuntimes(await api.getRuntimeStatuses(true));
    } catch (err) {
      pushToast("error", String(err));
    } finally {
      setCheckingUpdates(false);
    }
  };

  const handleInstallRuntime = async (comp: RuntimeComponent) => {
    setBusyComp(comp);
    try {
      await api.installRuntimeComponent(comp, draft.github_mirror || undefined);
      await refreshTools();
      setDraft(await api.getConfig());
      setRuntimes(await api.getRuntimeStatuses(false));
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
      setDraft(await api.getConfig());
      setRuntimes(await api.getRuntimeStatuses(false));
    } catch (err) {
      pushToast("error", String(err));
    } finally {
      setBusyComp(null);
    }
  };

  const handleSave = async () => {
    if (isTauriRuntime()) {
      try {
        await (draft.autostart ? enableAutostart() : disableAutostart());
      } catch (err) {
        pushToast("warn", `开机自启更新失败: ${String(err)}`);
      }
    }
    await saveConfig(draft);
  };

  return (
    <div className="mx-auto max-w-[720px] space-y-5">
      <PageHeader
        title="设置"
        actions={
          <SpringButton variant="primary" onClick={handleSave}>
            保存
          </SpringButton>
        }
      />

      <InsetGroup title="通用">
        <SettingRow label="默认预设">
          <select
            value={draft.client.default_profile}
            onChange={(e) =>
              setDraft({
                ...draft,
                client: { ...draft.client, default_profile: e.target.value },
              })
            }
            className="h-8 rounded-control bg-chrome-100 px-2 text-body text-ink-900 focus:bg-white"
          >
            {draft.profile.map((p) => (
              <option key={p.id} value={p.id}>
                {p.name}
              </option>
            ))}
          </select>
        </SettingRow>
        <SettingRow label="剪贴板同步" hint="仅串流期间">
          <select
            value={draft.client.clipboard_sync}
            onChange={(e) =>
              setDraft({
                ...draft,
                client: { ...draft.client, clipboard_sync: e.target.value },
              })
            }
            className="h-8 rounded-control bg-chrome-100 px-2 text-body text-ink-900 focus:bg-white"
          >
            <option value="both">双向</option>
            <option value="to_host">仅发送到被控端</option>
            <option value="from_host">仅接收</option>
            <option value="off">关闭</option>
          </select>
        </SettingRow>
        <SettingRow label="开机自启">
          <Switch
            checked={draft.autostart}
            onChange={(v) => setDraft({ ...draft, autostart: v })}
          />
        </SettingRow>
        <SettingRow label="唤出热键" hint={draft.hotkey} />
        <SettingRow label="接收目录">
          <input
            value={draft.host.download_dir}
            onChange={(e) =>
              setDraft({
                ...draft,
                host: { ...draft.host, download_dir: e.target.value },
              })
            }
            className="h-8 w-64 rounded-control bg-chrome-100 px-2.5 font-mono text-body text-ink-900 focus:bg-white"
          />
        </SettingRow>
        <SettingRow label="引导向导" hint="重新检查组网模式与运行环境">
          <SpringButton variant="secondary" size="sm" onClick={() => setShowWizard(true)}>
            打开
          </SpringButton>
        </SettingRow>
      </InsetGroup>

      <InsetGroup
        title="运行环境"
        footer={runtimeDir ? `托管目录 ${runtimeDir}` : undefined}
      >
        {runtimes.length === 0 ? (
          <SettingRow label="运行环境" hint="内置组件已托管，点击右侧检查更新">
            <SpringButton
              variant="ghost"
              size="sm"
              disabled={checkingUpdates}
              onClick={handleCheckRuntimeUpdates}
            >
              <RefreshCw
                className={`h-3 w-3 ${checkingUpdates ? "animate-spin" : ""}`}
                strokeWidth={2}
              />
              检查更新
            </SpringButton>
          </SettingRow>
        ) : (
          <>
            {runtimes.map((rt) => {
              const prog = runtimeProgress[rt.component];
              return (
                <div key={rt.component} className="px-3.5 py-2.5">
                  <div className="flex items-center gap-2.5">
                    <span className="min-w-0 flex-1">
                      <span className="flex items-center gap-2">
                        <span className="truncate text-body text-ink-900">
                          {rt.display_name}
                        </span>
                        {rt.managed_installed ? (
                          <Pill tone="brand">{rt.managed_version ?? "托管"}</Pill>
                        ) : rt.bundled_installed ? (
                          <Pill tone="green">{rt.bundled_version ?? "内置"}</Pill>
                        ) : (
                          <Pill tone="neutral">未安装</Pill>
                        )}
                      </span>
                      {rt.latest_version && (
                        <span className="block font-mono text-caption text-ink-400">
                          最新 {rt.latest_version}
                        </span>
                      )}
                    </span>
                    <SpringButton
                      variant="secondary"
                      size="sm"
                      disabled={busyComp !== null}
                      onClick={() => handleInstallRuntime(rt.component)}
                    >
                      <Download className="h-3 w-3" strokeWidth={2} />
                      {busyComp === rt.component
                        ? "处理中"
                        : rt.managed_installed || rt.bundled_installed
                        ? "更新"
                        : "安装"}
                    </SpringButton>
                    {rt.component === "sunshine" && (
                      <SpringButton
                        variant="ghost"
                        size="sm"
                        disabled={busyComp !== null}
                        onClick={() => handleInstallRuntime("sunshine_msi")}
                      >
                        MSI
                      </SpringButton>
                    )}
                    {rt.managed_installed && rt.component !== "tailscale" && (
                      <button
                        type="button"
                        onClick={() => handleRemoveRuntime(rt.component)}
                        aria-label="移除"
                        className="press rounded-control p-1.5 text-ink-400 hover:bg-system-red/12 hover:text-system-red"
                      >
                        <Trash2 className="h-4 w-4" strokeWidth={2} />
                      </button>
                    )}
                  </div>
                  {prog && (
                    <div className="mt-2 space-y-1">
                      <div className="flex justify-between text-caption text-ink-500">
                        <span>{prog.message}</span>
                        <span className="font-mono tabular-nums">{prog.percent.toFixed(0)}%</span>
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
                          style={{ width: `${Math.min(100, Math.max(4, prog.percent))}%` }}
                        />
                      </div>
                    </div>
                  )}
                </div>
              );
            })}
            <div className="flex justify-end px-3.5 py-2.5">
              <SpringButton
                variant="ghost"
                size="sm"
                disabled={checkingUpdates}
                onClick={handleCheckRuntimeUpdates}
              >
                <RefreshCw
                  className={`h-3 w-3 ${checkingUpdates ? "animate-spin" : ""}`}
                  strokeWidth={2}
                />
                检查更新
              </SpringButton>
            </div>
          </>
        )}
      </InsetGroup>

      {/* flush 模式避免双层白卡套框 */}
      <Disclosure title="高级" summary="镜像、路径、ACL" flush>
        <SettingRow label="GitHub 镜像" hint="仅 HTTPS，留空直连">
          <input
            value={draft.github_mirror}
            onChange={(e) => setDraft({ ...draft, github_mirror: e.target.value })}
            className="h-8 w-64 rounded-control bg-chrome-100 px-2.5 font-mono text-body text-ink-900 focus:bg-white"
          />
        </SettingRow>

        <SettingRow label="日志级别">
          <select
            value={draft.log_level}
            onChange={(e) => setDraft({ ...draft, log_level: e.target.value })}
            className="h-8 rounded-control bg-chrome-100 px-2 text-body text-ink-900 focus:bg-white"
          >
            <option value="error">error</option>
            <option value="warn">warn</option>
            <option value="info">info</option>
            <option value="debug">debug</option>
          </select>
        </SettingRow>

        <div className="flex items-center justify-between bg-chrome-100/60 px-3.5 py-1.5">
          <span className="text-caption font-medium text-ink-500">
            可执行路径（留空自动查找）
          </span>
          <button
            type="button"
            onClick={() => refreshTools().then(() => pushToast("info", "已重新探测"))}
            className="press text-caption font-medium text-brand-600"
          >
            重新探测
          </button>
        </div>

        {PATH_KEYS.map(([key, label]) => (
          <SettingRow key={key} label={label}>
            <input
              value={draft.paths[key]}
              onChange={(e) =>
                setDraft({
                  ...draft,
                  paths: { ...draft.paths, [key]: e.target.value },
                })
              }
              className="h-8 w-64 rounded-control bg-chrome-100 px-2.5 font-mono text-body text-ink-900 focus:bg-white"
            />
          </SettingRow>
        ))}

        <div className="space-y-2 px-3.5 py-3">
          <div className="flex items-center justify-between">
            <span className="text-body text-ink-900">Tailscale ACL 模板</span>
            <SpringButton
              variant="secondary"
              size="sm"
              onClick={() =>
                navigator.clipboard
                  .writeText(ACL_TEMPLATE)
                  .then(() => pushToast("success", "已复制"))
                  .catch(() => {})
              }
            >
              <Copy className="h-3 w-3" strokeWidth={2} />
              复制
            </SpringButton>
          </div>
          <pre className="overflow-x-auto rounded-control bg-chrome-100 p-2.5 font-mono text-caption text-ink-500">
            {ACL_TEMPLATE}
          </pre>
        </div>
      </Disclosure>

      <InsetGroup title="关于" footer="独立进程编排，不修改也不静态链接第三方源码。">
        <SettingRow label="版本" hint={`v${APP_VERSION}`} />
        <SettingRow label="EasyTier" hint="Apache-2.0" />
        <SettingRow label="Sunshine" hint="GPL-3.0" />
        <SettingRow label="Moonlight Qt" hint="GPL-3.0" />
        <SettingRow label="Tailscale" hint="BSD-3-Clause · 可选" />
      </InsetGroup>
    </div>
  );
}
