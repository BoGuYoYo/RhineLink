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
import { api, isTauriRuntime, type SunshinePairedClient } from "@/api/tauri";
import { useAppStore } from "@/stores/appStore";

export function HostSettings() {
  const {
    config,
    hostInfo,
    refreshHostInfo,
    toggleHost,
    saveConfig,
    applyConfig,
    pushToast,
  } = useAppStore();

  const [selectedGpu, setSelectedGpu] = useState("");
  const [selectedOutput, setSelectedOutput] = useState("");
  const [allowLan, setAllowLan] = useState(true);
  const [busy, setBusy] = useState(false);
  const [bindUser, setBindUser] = useState("");
  const [bindPassword, setBindPassword] = useState("");
  const [sunshineClients, setSunshineClients] = useState<
    SunshinePairedClient[]
  >([]);

  useEffect(() => {
    refreshHostInfo();
    if (isTauriRuntime()) {
      api
        .listLocalSunshineClients()
        .then(setSunshineClients)
        .catch(() => {});
    }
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
    setBindUser((prev) => prev || config.host.sunshine_user || "");
  }, [hostInfo, config]);

  const handleBindSunshineCreds = async () => {
    if (!bindUser.trim() || !bindPassword) {
      pushToast("warn", "请填写本机已有 Sunshine 网页后台的用户名与密码");
      return;
    }
    setBusy(true);
    try {
      const info = await api.bindSunshineCredentials(
        bindUser.trim(),
        bindPassword
      );
      setBindPassword("");
      await refreshHostInfo();
      pushToast(
        "success",
        `Sunshine 凭据验证并绑定成功（${info.sunshine_service.state_text}），现在支持远程免 PIN 自动配对`
      );
    } catch (err) {
      pushToast("error", String(err));
    } finally {
      setBusy(false);
    }
  };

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
    try {
      await api.revokeTrustedClient(keyId);
      const updated = await api.getConfig();
      applyConfig(updated);
      pushToast("info", "已撤销该设备的互信权限");
    } catch (err) {
      pushToast("error", `撤销互信失败: ${String(err)}`);
    }
  };

  const handleUnpairSunshine = async (uuid: string) => {
    try {
      await api.unpairSunshineClient(uuid);
      setSunshineClients((prev) => prev.filter((x) => x.uuid !== uuid));
      pushToast("info", "已解除该 Moonlight 配对");
    } catch (err) {
      pushToast("error", `解除配对失败: ${String(err)}`);
    }
  };

  return (
    <div className="mx-auto max-w-5xl space-y-6">
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div>
          <h1 className="text-[20px] font-bold tracking-tight text-ink-900">
            被控端 Host 设置
          </h1>
          <p className="mt-0.5 text-xs text-ink-500">
            管理本机控制通道 Agent (:47100)、Sunshine 编码显卡锁定、虚拟显示器与互信设备
          </p>
        </div>

        <button
          type="button"
          onClick={() => toggleHost(!(hostInfo?.agent_running ?? false))}
          className={`inline-flex items-center gap-2 rounded-xl px-4 py-2 text-xs font-semibold transition ${
            hostInfo?.agent_running
              ? "border border-rose-200 bg-rose-50 text-rose-600 hover:bg-rose-100"
              : "bg-brand-600 text-white hover:bg-brand-700"
          }`}
        >
          <Power className="h-3.5 w-3.5" strokeWidth={1.75} />
          {hostInfo?.agent_running ? "停止 Host Agent" : "启动 Host Agent"}
        </button>
      </div>

      {/* Status Cards */}
      <div className="grid grid-cols-1 gap-4 md:grid-cols-3">
        <div className="rounded-2xl border border-chrome-200 bg-chrome-50/70 p-4">
          <div className="text-xs font-medium text-ink-500">控制通道监听</div>
          <div className="mt-1.5 font-mono text-sm font-semibold text-brand-600">
            {hostInfo?.agent_address ?? "未运行"}
          </div>
          <div className="mt-1 font-mono text-[11px] text-ink-400">
            KeyID: {hostInfo?.key_id ?? "-"}
          </div>
        </div>

        <div className="rounded-2xl border border-chrome-200 bg-chrome-50/70 p-4">
          <div className="flex items-center justify-between text-xs font-medium text-ink-500">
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
              className="text-[11px] font-medium text-brand-600 hover:text-brand-700"
            >
              {hostInfo?.sunshine_service.running
                ? "停止便携进程"
                : "启动便携版"}
            </button>
          </div>
          <div className="mt-1.5 text-sm font-semibold text-ink-900">
            {hostInfo?.sunshine_service.state_text ?? "检测中"}
          </div>
          <div className="mt-1 text-[11px] text-ink-500">
            API 凭据：
            {hostInfo?.sunshine_creds_configured
              ? "已存入 Windows 凭据管理器"
              : "尚未初始化"}
          </div>
        </div>

        <div className="rounded-2xl border border-chrome-200 bg-chrome-50/70 p-4">
          <div className="text-xs font-medium text-ink-500">
            物理主网卡 MAC (用于 WOL)
          </div>
          <div className="mt-1.5 font-mono text-sm font-semibold text-ink-900">
            {hostInfo?.primary_mac ?? "未检测到"}
          </div>
          <div className="mt-1 text-[11px] text-ink-500">
            互信客户端连接时自动同步以便远程唤醒
          </div>
        </div>
      </div>

      {/* GPU & Display Binding */}
      <div className="rounded-2xl border border-chrome-200 bg-white p-5 shadow-card">
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2 text-sm font-semibold text-ink-900">
            <Cpu className="h-4 w-4 text-brand-600" strokeWidth={1.75} />
            Sunshine 硬件编码与显卡锁定
          </div>
          <button
            type="button"
            onClick={() => refreshHostInfo()}
            className="inline-flex items-center gap-1 text-xs font-medium text-brand-600 hover:text-brand-700"
          >
            <RefreshCw className="h-3 w-3" strokeWidth={1.75} />
            重新枚举硬件
          </button>
        </div>

        <p className="mt-1 text-xs text-ink-500">
          若机器安装了 Parsec / MuMu / GameViewer 虚拟显卡，建议显式锁定物理独立显卡，防止 Sunshine 抓错适配器黑屏。
        </p>

        <div className="mt-4 grid grid-cols-1 gap-4 md:grid-cols-2">
          <div>
            <label className="mb-1 block text-xs font-medium text-ink-700">
              编码适配器 (adapter_name)
            </label>
            <select
              value={selectedGpu}
              onChange={(e) => setSelectedGpu(e.target.value)}
              className="w-full rounded-xl border border-chrome-300 bg-chrome-50 px-3 py-2 text-xs text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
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
            <label className="mb-1 block text-xs font-medium text-ink-700">
              默认串流显示器 (output_name)
            </label>
            <select
              value={selectedOutput}
              onChange={(e) => setSelectedOutput(e.target.value)}
              className="w-full rounded-xl border border-chrome-300 bg-chrome-50 px-3 py-2 text-xs text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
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
            <label className="mb-1 block text-xs font-medium text-ink-700">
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
              className="w-full rounded-xl border border-chrome-300 bg-chrome-50 px-3 py-2 text-xs text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
            >
              <option value="parsec">复用 Parsec Virtual Display Adapter</option>
              <option value="vdd">Virtual Display Driver (VDD)</option>
              <option value="none">不使用虚拟屏</option>
            </select>
          </div>

          <div className="flex flex-col justify-end gap-2">
            <label className="flex items-center gap-2 text-xs text-ink-700">
              <input
                type="checkbox"
                checked={allowLan}
                onChange={(e) => setAllowLan(e.target.checked)}
                className="accent-brand-600"
              />
              防火墙除 Tailscale 100.64.0.0/10 外同时放行同局域网 (LocalSubnet)
            </label>
            <label className="flex items-center gap-2 text-xs text-ink-700">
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
                className="accent-brand-600"
              />
              对未互信设备隐藏 GPU / MAC / Sunshine 状态（多人 Tailnet 推荐）
            </label>
          </div>
        </div>

        <div className="mt-5 flex flex-wrap gap-3 border-t border-chrome-200 pt-4">
          <button
            type="button"
            disabled={busy}
            onClick={handleInitSunshine}
            className="inline-flex items-center gap-1.5 rounded-xl bg-brand-600 px-4 py-2 text-xs font-semibold text-white transition hover:bg-brand-700 disabled:opacity-50"
          >
            <Sparkles className="h-3.5 w-3.5" strokeWidth={1.75} />
            {busy ? "执行中..." : "一键初始化 Sunshine + 锁定显卡 + 防火墙"}
          </button>
          <button
            type="button"
            disabled={busy}
            onClick={handleSyncApps}
            className="inline-flex items-center gap-1.5 rounded-xl border border-chrome-300 bg-white px-4 py-2 text-xs font-medium text-ink-700 transition hover:border-brand-500 hover:text-brand-600 disabled:opacity-50"
          >
            <Monitor className="h-3.5 w-3.5" strokeWidth={1.75} />
            同步 RL·Desktop / RL·Game / RL·Headless / RL·Steam
          </button>
        </div>

        {/* Bind existing Sunshine WebUI credentials without overwriting user's password */}
        <div className="mt-4 rounded-xl border border-chrome-200 bg-chrome-50/70 p-4">
          <div className="text-xs font-semibold text-ink-900">
            已有本机 Sunshine？直接绑定现有网页后台账号（免 UAC，不修改原密码）
          </div>
          <p className="mt-1 text-[11px] text-ink-500">
            如果你原本就安装并配置过 Sunshine，输入 https://localhost:47990 的登录用户名与密码即可让互信控制端全自动免 PIN 配对。
          </p>
          <div className="mt-3 flex flex-wrap items-center gap-2">
            <input
              value={bindUser}
              onChange={(e) => setBindUser(e.target.value)}
              placeholder="Sunshine 用户名"
              className="w-40 rounded-xl border border-chrome-300 bg-white px-3 py-1.5 font-mono text-xs text-ink-900 focus:border-brand-500 focus:outline-none"
            />
            <input
              type="password"
              value={bindPassword}
              onChange={(e) => setBindPassword(e.target.value)}
              placeholder="Sunshine 密码"
              className="w-48 rounded-xl border border-chrome-300 bg-white px-3 py-1.5 font-mono text-xs text-ink-900 focus:border-brand-500 focus:outline-none"
            />
            <button
              type="button"
              disabled={busy}
              onClick={handleBindSunshineCreds}
              className="rounded-xl bg-ink-900 px-3.5 py-1.5 text-xs font-semibold text-white transition hover:bg-ink-700 disabled:opacity-50"
            >
              验证并绑定凭据
            </button>
          </div>
        </div>
      </div>

      {/* Trusted Clients & Sunshine Paired Clients */}
      <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
        <div className="rounded-2xl border border-chrome-200 bg-white p-5 shadow-card">
          <div className="mb-3 flex items-center gap-2 text-sm font-semibold text-ink-900">
            <Shield className="h-4 w-4 text-emerald-600" strokeWidth={1.75} />
            已互信的 RhineLink 控制端 (Ed25519)
          </div>
          {(config?.trusted_clients ?? []).length === 0 ? (
            <div className="text-xs text-ink-400">
              暂无已互信客户端。客户端发起互信时，本机会弹出 6 位安全核对码。
            </div>
          ) : (
            <div className="space-y-2">
              {config?.trusted_clients.map((c) => (
                <div
                  key={c.key_id}
                  className="flex items-center justify-between rounded-xl border border-chrome-200 bg-chrome-50 px-3.5 py-2.5 text-xs"
                >
                  <div>
                    <div className="font-medium text-ink-900">{c.name}</div>
                    <div className="font-mono text-[11px] text-ink-500">
                      {c.key_id}
                    </div>
                  </div>
                  <button
                    type="button"
                    onClick={() => handleRevokeClient(c.key_id)}
                    className="rounded-lg p-1.5 text-ink-400 transition hover:bg-rose-50 hover:text-rose-600"
                    title="撤销信任"
                  >
                    <Trash2 className="h-3.5 w-3.5" strokeWidth={1.75} />
                  </button>
                </div>
              ))}
            </div>
          )}
        </div>

        <div className="rounded-2xl border border-chrome-200 bg-white p-5 shadow-card">
          <div className="mb-3 flex items-center gap-2 text-sm font-semibold text-ink-900">
            <Monitor className="h-4 w-4 text-brand-600" strokeWidth={1.75} />
            Sunshine 已配对 Moonlight 客户端
          </div>
          {sunshineClients.length === 0 ? (
            <div className="text-xs text-ink-400">
              暂无已配对列表（请先完成 Sunshine 初始化并启动服务）。
            </div>
          ) : (
            <div className="space-y-2">
              {sunshineClients.map((c) => (
                <div
                  key={c.uuid}
                  className="flex items-center justify-between rounded-xl border border-chrome-200 bg-chrome-50 px-3.5 py-2.5 text-xs"
                >
                  <div>
                    <div className="font-medium text-ink-900">
                      {c.name || "Moonlight Client"}
                    </div>
                    <div className="font-mono text-[11px] text-ink-500">
                      {c.uuid}
                    </div>
                  </div>
                  <button
                    type="button"
                    onClick={() => handleUnpairSunshine(c.uuid)}
                    className="text-xs font-medium text-rose-600 hover:underline"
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
