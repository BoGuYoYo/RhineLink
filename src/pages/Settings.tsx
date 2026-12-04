import { useEffect, useState } from "react";
import { disable as disableAutostart, enable as enableAutostart } from "@tauri-apps/plugin-autostart";
import { Copy, RefreshCw, Save, ShieldCheck } from "lucide-react";
import { isTauriRuntime, type AppConfig } from "@/api/tauri";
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
  const { config, saveConfig, refreshTools, pushToast } = useAppStore();
  const [draft, setDraft] = useState<AppConfig | null>(config);

  useEffect(() => {
    setDraft(config);
  }, [config]);

  if (!draft) return null;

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
      <div className="flex items-center justify-between">
        <div>
          <h1 className="text-xl font-semibold text-slate-100">系统设置</h1>
          <p className="mt-1 text-xs text-slate-400">
            开机自启、剪贴板策略、外部程序路径、Tailscale ACL 安全模板与开源许可
          </p>
        </div>

        <button
          type="button"
          onClick={handleSave}
          className="inline-flex items-center gap-1.5 rounded-lg bg-rhine-amber px-4 py-2 text-xs font-semibold text-obsidian-950 hover:bg-rhine-gold"
        >
          <Save className="h-3.5 w-3.5" />
          保存全部设置
        </button>
      </div>

      {/* General */}
      <div className="rounded-xl border border-obsidian-700 bg-obsidian-900 p-5">
        <h2 className="text-sm font-semibold text-slate-100">常规与办公增强</h2>
        <div className="mt-4 grid grid-cols-1 gap-4 md:grid-cols-2">
          <div>
            <label className="mb-1 block text-xs text-slate-400">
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
              className="w-full rounded-lg border border-obsidian-600 bg-obsidian-950 px-3 py-2 text-xs text-slate-100"
            >
              <option value="both">双向同步（文本 + PNG 图片）</option>
              <option value="to_host">仅本机 → 被控端</option>
              <option value="from_host">仅被控端 → 本机</option>
              <option value="off">关闭剪贴板同步</option>
            </select>
          </div>

          <div>
            <label className="mb-1 block text-xs text-slate-400">默认连接预设</label>
            <select
              value={draft.client.default_profile}
              onChange={(e) =>
                setDraft({
                  ...draft,
                  client: { ...draft.client, default_profile: e.target.value },
                })
              }
              className="w-full rounded-lg border border-obsidian-600 bg-obsidian-950 px-3 py-2 text-xs text-slate-100"
            >
              {draft.profile.map((p) => (
                <option key={p.id} value={p.id}>
                  {p.name}
                </option>
              ))}
            </select>
          </div>

          <div>
            <label className="mb-1 block text-xs text-slate-400">日志级别</label>
            <select
              value={draft.log_level}
              onChange={(e) => setDraft({ ...draft, log_level: e.target.value })}
              className="w-full rounded-lg border border-obsidian-600 bg-obsidian-950 px-3 py-2 text-xs text-slate-100"
            >
              <option value="error">error</option>
              <option value="warn">warn</option>
              <option value="info">info (推荐)</option>
              <option value="debug">debug</option>
            </select>
          </div>

          <div>
            <label className="mb-1 block text-xs text-slate-400">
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
              className="w-full rounded-lg border border-obsidian-600 bg-obsidian-950 px-3 py-2 font-mono text-xs text-slate-100"
            />
          </div>
        </div>

        <div className="mt-4 flex flex-wrap gap-6 border-t border-obsidian-800 pt-4 text-xs text-slate-300">
          <label className="flex items-center gap-2">
            <input
              type="checkbox"
              checked={draft.autostart}
              onChange={(e) =>
                setDraft({ ...draft, autostart: e.target.checked })
              }
              className="accent-rhine-amber"
            />
            开机自动启动 RhineLink（常驻系统托盘）
          </label>
          <span className="text-slate-500">
            唤出热键：<code className="font-mono text-rhine-cyan">{draft.hotkey}</code>
          </span>
        </div>
      </div>

      {/* Paths */}
      <div className="rounded-xl border border-obsidian-700 bg-obsidian-900 p-5">
        <div className="flex items-center justify-between">
          <h2 className="text-sm font-semibold text-slate-100">外部三件套路径</h2>
          <button
            type="button"
            onClick={() => refreshTools().then(() => pushToast("info", "已重新探测路径"))}
            className="inline-flex items-center gap-1 text-xs text-rhine-cyan hover:underline"
          >
            <RefreshCw className="h-3 w-3" />
            自动重新探测
          </button>
        </div>

        <div className="mt-4 space-y-3 text-xs">
          {(
            [
              ["tailscale", "Tailscale CLI (tailscale.exe)"],
              ["sunshine", "Sunshine (sunshine.exe)"],
              ["moonlight", "Moonlight (Moonlight.exe)"],
            ] as const
          ).map(([key, label]) => (
            <div key={key}>
              <label className="mb-1 block text-slate-400">{label}</label>
              <input
                value={draft.paths[key]}
                onChange={(e) =>
                  setDraft({
                    ...draft,
                    paths: { ...draft.paths, [key]: e.target.value },
                  })
                }
                placeholder="留空则按注册表/默认路径自动查找"
                className="w-full rounded-lg border border-obsidian-600 bg-obsidian-950 px-3 py-2 font-mono text-slate-100"
              />
            </div>
          ))}
        </div>
      </div>

      {/* Security ACL template */}
      <div className="rounded-xl border border-obsidian-700 bg-obsidian-900 p-5">
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2 text-sm font-semibold text-slate-100">
            <ShieldCheck className="h-4 w-4 text-rhine-emerald" />
            Tailscale ACL 推荐最小权限模板
          </div>
          <button
            type="button"
            onClick={() => {
              navigator.clipboard.writeText(ACL_TEMPLATE);
              pushToast("success", "ACL 模板已复制到剪贴板");
            }}
            className="inline-flex items-center gap-1 text-xs text-rhine-gold hover:underline"
          >
            <Copy className="h-3.5 w-3.5" />
            复制 JSON
          </button>
        </div>
        <pre className="mt-3 overflow-x-auto rounded-lg border border-obsidian-800 bg-obsidian-950 p-3.5 font-mono text-[11px] text-slate-300">
          {ACL_TEMPLATE}
        </pre>
      </div>

      {/* About & GPLv3 compliance */}
      <div className="rounded-xl border border-obsidian-700 bg-obsidian-900 p-5 text-xs text-slate-400">
        <h2 className="text-sm font-semibold text-slate-100">关于 RhineLink 与第三方许可</h2>
        <p className="mt-2 leading-relaxed">
          RhineLink 仅作为独立进程编排外壳，通过 CLI 与本机 API 调度外部安装的{" "}
          <span className="text-slate-200">Sunshine (GPLv3)</span>、
          <span className="text-slate-200">Moonlight Qt (GPLv3)</span> 与{" "}
          <span className="text-slate-200">Tailscale (BSD-3-Clause)</span>
          ，不修改也不静态链接其源码。完整第三方许可与源码地址见随包附带的{" "}
          <code className="font-mono text-rhine-cyan">THIRD_PARTY_LICENSES.md</code>。
        </p>
      </div>
    </div>
  );
}
