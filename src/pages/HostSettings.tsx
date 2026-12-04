import { useEffect, useState } from "react";
import {
  Cpu,
  Monitor,
  Power,
  RefreshCw,
  Shield,
  Sparkles,
  Trash2,
} from "lucide-react";
import { api, type SunshinePairedClient } from "@/api/tauri";
import { useAppStore } from "@/stores/appStore";

export function HostSettings() {
  const {
    config,
    hostInfo,
    refreshHostInfo,
    toggleHost,
    saveConfig,
    pushToast,
  } = useAppStore();

  const [selectedGpu, setSelectedGpu] = useState("");
  const [selectedOutput, setSelectedOutput] = useState("");
  const [allowLan, setAllowLan] = useState(true);
  const [busy, setBusy] = useState(false);
  const [sunshineClients, setSunshineClients] = useState<SunshinePairedClient[]>([]);

  useEffect(() => {
    refreshHostInfo();
    api
      .listLocalSunshineClients()
      .then(setSunshineClients)
      .catch(() => {});
  }, []);

  useEffect(() => {
    if (!hostInfo || !config) return;
    setSelectedGpu(
      config.host.adapter_name ||
        hostInfo.gpus.find((g) => g.recommended)?.name ||
        hostInfo.gpus[0]?.name ||
        ""
    );
    setSelectedOutput(config.host.output_name || "");
  }, [hostInfo, config]);

  const handleInitSunshine = async () => {
    setBusy(true);
    try {
      const res = await api.initSunshine(selectedGpu, selectedOutput, allowLan);
      pushToast(
        "success",
        `Sunshine 初始化完成：已写入配置并同步 ${res.synced_apps.join(" / ")}`
      );
      await refreshHostInfo();
    } catch (err) {
      pushToast("error", String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleSyncApps = async () => {
    setBusy(true);
    try {
      const list = await api.syncSunshineApps();
      pushToast("success", `已同步 Sunshine 应用: ${list.join("、")}`);
    } catch (err) {
      pushToast("error", String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleRevokeClient = async (keyId: string) => {
    await api.revokeTrustedClient(keyId);
    const updated = await api.getConfig();
    await saveConfig(updated);
  };

  return (
    <div className="space-y-6">
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div>
          <h1 className="text-xl font-semibold text-slate-100">被控端 Host 设置</h1>
          <p className="mt-1 text-xs text-slate-400">
            管理本机控制通道 Agent (:47100)、Sunshine 编码显卡锁定、虚拟显示器与互信设备
          </p>
        </div>

        <button
          type="button"
          onClick={() => toggleHost(!(hostInfo?.agent_running ?? false))}
          className={`inline-flex items-center gap-2 rounded-lg px-4 py-2 text-xs font-semibold transition ${
            hostInfo?.agent_running
              ? "border border-rhine-rose/40 bg-rhine-rose/10 text-rhine-rose hover:bg-rhine-rose/20"
              : "bg-rhine-emerald text-obsidian-950 hover:bg-emerald-300"
          }`}
        >
          <Power className="h-3.5 w-3.5" />
          {hostInfo?.agent_running ? "停止 Host Agent" : "启动 Host Agent"}
        </button>
      </div>

      {/* Status Cards */}
      <div className="grid grid-cols-1 gap-4 md:grid-cols-3">
        <div className="rounded-xl border border-obsidian-700 bg-obsidian-900 p-4">
          <div className="text-xs text-slate-400">控制通道监听</div>
          <div className="mt-1.5 font-mono text-sm font-semibold text-rhine-cyan">
            {hostInfo?.agent_address ?? "未运行"}
          </div>
          <div className="mt-1 font-mono text-[11px] text-slate-500">
            KeyID: {hostInfo?.key_id ?? "-"}
          </div>
        </div>
        <div className="rounded-xl border border-obsidian-700 bg-obsidian-900 p-4">
          <div className="flex items-center justify-between text-xs text-slate-400">
            <span>Sunshine 运行状态</span>
            <button
              type="button"
              onClick={async () => {
                try {
                  await api.toggleManagedSunshine(
                    !(hostInfo?.sunshine_service.running ?? false)
                  );
                  await refreshHostInfo();
                  pushToast(
                    "success",
                    hostInfo?.sunshine_service.running
                      ? "已停止便携托管版 Sunshine"
                      : "已以用户态启动便携版 Sunshine"
                  );
                } catch (err) {
                  pushToast("error", String(err));
                }
              }}
              className="text-[11px] text-rhine-cyan hover:underline"
            >
              {hostInfo?.sunshine_service.running
                ? "停止便携进程"
                : "用户态启动便携版"}
            </button>
          </div>
          <div className="mt-1.5 text-sm font-semibold text-slate-100">
            {hostInfo?.sunshine_service.state_text ?? "检测中"}
          </div>
          <div className="mt-1 text-[11px] text-slate-500">
            API 凭据：
            {hostInfo?.sunshine_creds_configured
              ? "已存入 Windows 凭据管理器"
              : "尚未初始化"}
          </div>
        </div>
        <div className="rounded-xl border border-obsidian-700 bg-obsidian-900 p-4">
          <div className="text-xs text-slate-400">物理主网卡 MAC (用于 WOL)</div>
          <div className="mt-1.5 font-mono text-sm font-semibold text-rhine-gold">
            {hostInfo?.primary_mac ?? "未检测到"}
          </div>
          <div className="mt-1 text-[11px] text-slate-500">
            客户端连接时自动上报以便远程唤醒
          </div>
        </div>
      </div>

      {/* GPU & Display Binding */}
      <div className="rounded-xl border border-obsidian-700 bg-obsidian-900 p-5">
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2 text-sm font-semibold text-slate-100">
            <Cpu className="h-4 w-4 text-rhine-amber" />
            Sunshine 硬件编码与显卡锁定
          </div>
          <button
            type="button"
            onClick={() => refreshHostInfo()}
            className="inline-flex items-center gap-1 text-xs text-slate-400 hover:text-slate-100"
          >
            <RefreshCw className="h-3 w-3" />
            重新枚举硬件
          </button>
        </div>

        <p className="mt-1 text-xs text-slate-400">
          若机器安装了 Parsec / MuMu / GameViewer 虚拟显卡，务必显式锁定物理独立显卡，防止 Sunshine 抓错适配器黑屏。
        </p>

        <div className="mt-4 grid grid-cols-1 gap-4 md:grid-cols-2">
          <div>
            <label className="mb-1 block text-xs text-slate-400">
              编码适配器 (adapter_name)
            </label>
            <select
              value={selectedGpu}
              onChange={(e) => setSelectedGpu(e.target.value)}
              className="w-full rounded-lg border border-obsidian-600 bg-obsidian-950 px-3 py-2 text-xs text-slate-100"
            >
              {(hostInfo?.gpus ?? []).map((g) => (
                <option key={g.name} value={g.name}>
                  {g.name}
                  {g.recommended ? " ★推荐" : ""}
                  {g.is_virtual ? " [虚拟显卡 - 不建议编码]" : ""}
                  {g.supports_nvenc ? " (NVENC)" : ""}
                </option>
              ))}
            </select>
          </div>

          <div>
            <label className="mb-1 block text-xs text-slate-400">
              默认串流显示器 (output_name)
            </label>
            <select
              value={selectedOutput}
              onChange={(e) => setSelectedOutput(e.target.value)}
              className="w-full rounded-lg border border-obsidian-600 bg-obsidian-950 px-3 py-2 text-xs text-slate-100"
            >
              <option value="">自动主显示器</option>
              {(hostInfo?.displays ?? []).map((d) => (
                <option key={d.device_name} value={d.device_name}>
                  {d.device_name} · {d.width}×{d.height}@{d.refresh_hz}Hz
                  {d.is_primary ? " (主屏)" : ""}
                  {d.is_virtual ? " [虚拟屏]" : ""}
                </option>
              ))}
            </select>
          </div>

          <div>
            <label className="mb-1 block text-xs text-slate-400">
              无头模式虚拟屏方案 (RL·Headless)
            </label>
            <select
              value={config?.host.virtual_display ?? "parsec"}
              onChange={(e) => {
                if (config) {
                  saveConfig({
                    ...config,
                    host: { ...config.host, virtual_display: e.target.value },
                  });
                }
              }}
              className="w-full rounded-lg border border-obsidian-600 bg-obsidian-950 px-3 py-2 text-xs text-slate-100"
            >
              <option value="parsec">复用 Parsec Virtual Display Adapter</option>
              <option value="vdd">Virtual Display Driver (VDD)</option>
              <option value="none">不使用虚拟屏</option>
            </select>
          </div>

          <div className="flex flex-col justify-end gap-2">
            <label className="flex items-center gap-2 text-xs text-slate-300">
              <input
                type="checkbox"
                checked={allowLan}
                onChange={(e) => setAllowLan(e.target.checked)}
                className="accent-rhine-amber"
              />
              防火墙除 Tailscale 100.64.0.0/10 外同时放行同局域网 (LocalSubnet)
            </label>
            <label className="flex items-center gap-2 text-xs text-slate-300">
              <input
                type="checkbox"
                checked={!(config?.host.expose_device_fingerprint ?? false)}
                onChange={(e) => {
                  if (config) {
                    saveConfig({
                      ...config,
                      host: {
                        ...config.host,
                        expose_device_fingerprint: !e.target.checked,
                      },
                    });
                  }
                }}
                className="accent-rhine-amber"
              />
              对未互信设备隐藏 GPU / MAC / Sunshine 状态（多人 Tailnet 推荐）
            </label>
          </div>
        </div>

        <div className="mt-5 flex flex-wrap gap-3 border-t border-obsidian-800 pt-4">
          <button
            type="button"
            disabled={busy}
            onClick={handleInitSunshine}
            className="inline-flex items-center gap-1.5 rounded-lg bg-rhine-amber px-4 py-2 text-xs font-semibold text-obsidian-950 hover:bg-rhine-gold disabled:opacity-50"
          >
            <Sparkles className="h-3.5 w-3.5" />
            {busy ? "执行中..." : "一键初始化 Sunshine + 锁定显卡 + 防火墙"}
          </button>
          <button
            type="button"
            disabled={busy}
            onClick={handleSyncApps}
            className="inline-flex items-center gap-1.5 rounded-lg border border-rhine-cyan/40 bg-rhine-cyan/10 px-4 py-2 text-xs font-medium text-rhine-cyan hover:bg-rhine-cyan/20 disabled:opacity-50"
          >
            <Monitor className="h-3.5 w-3.5" />
            同步 RL·Desktop / RL·Game / RL·Headless / RL·Steam
          </button>
        </div>
      </div>

      {/* Trusted Clients & Sunshine Paired Clients */}
      <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
        <div className="rounded-xl border border-obsidian-700 bg-obsidian-900 p-5">
          <div className="mb-3 flex items-center gap-2 text-sm font-semibold text-slate-100">
            <Shield className="h-4 w-4 text-rhine-emerald" />
            已互信的 RhineLink 控制端 (Ed25519)
          </div>
          {(config?.trusted_clients ?? []).length === 0 ? (
            <div className="text-xs text-slate-500">
              暂无已互信客户端。客户端发起互信时，本机会弹出 6 位安全核对码。
            </div>
          ) : (
            <div className="space-y-2">
              {config?.trusted_clients.map((c) => (
                <div
                  key={c.key_id}
                  className="flex items-center justify-between rounded-lg border border-obsidian-800 bg-obsidian-950 px-3.5 py-2.5 text-xs"
                >
                  <div>
                    <div className="font-medium text-slate-100">{c.name}</div>
                    <div className="font-mono text-[11px] text-slate-500">
                      {c.key_id}
                    </div>
                  </div>
                  <button
                    type="button"
                    onClick={() => handleRevokeClient(c.key_id)}
                    className="rounded p-1.5 text-slate-400 hover:bg-rhine-rose/10 hover:text-rhine-rose"
                    title="撤销信任"
                  >
                    <Trash2 className="h-3.5 w-3.5" />
                  </button>
                </div>
              ))}
            </div>
          )}
        </div>

        <div className="rounded-xl border border-obsidian-700 bg-obsidian-900 p-5">
          <div className="mb-3 flex items-center gap-2 text-sm font-semibold text-slate-100">
            <Monitor className="h-4 w-4 text-rhine-cyan" />
            Sunshine 已配对 Moonlight 客户端
          </div>
          {sunshineClients.length === 0 ? (
            <div className="text-xs text-slate-500">
              暂无已配对列表（请先完成 Sunshine 初始化并启动服务）。
            </div>
          ) : (
            <div className="space-y-2">
              {sunshineClients.map((c) => (
                <div
                  key={c.uuid}
                  className="flex items-center justify-between rounded-lg border border-obsidian-800 bg-obsidian-950 px-3.5 py-2.5 text-xs"
                >
                  <div>
                    <div className="font-medium text-slate-100">
                      {c.name || "Moonlight Client"}
                    </div>
                    <div className="font-mono text-[11px] text-slate-500">
                      {c.uuid}
                    </div>
                  </div>
                  <button
                    type="button"
                    onClick={async () => {
                      await api.unpairSunshineClient(c.uuid);
                      setSunshineClients((prev) =>
                        prev.filter((x) => x.uuid !== c.uuid)
                      );
                      pushToast("info", "已解除该 Moonlight 配对");
                    }}
                    className="text-xs text-rhine-rose hover:underline"
                  >
                    解除配对
                  </button>
                </div>
              ))}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
