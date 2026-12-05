import { useEffect, useState } from "react";
import {
  CheckCircle2,
  ClipboardPaste,
  Copy,
  Dices,
  Eye,
  EyeOff,
  Globe,
  Power,
  RefreshCw,
  Save,
  ShieldCheck,
  Wifi,
} from "lucide-react";
import { api, isTauriRuntime, type NetworkMode } from "@/api/tauri";
import { useAppStore } from "@/stores/appStore";

export function Network() {
  const {
    config,
    easytierStatus,
    saveConfig,
    applyConfig,
    toggleEasyTier,
    refreshEasyTierStatus,
    refreshDevices,
    pushToast,
  } = useAppStore();

  const [networkName, setNetworkName] = useState("");
  const [networkSecret, setNetworkSecret] = useState("");
  const [showSecret, setShowSecret] = useState(false);
  const [publicNodesText, setPublicNodesText] = useState(
    "tcp://public.easytier.top:11010"
  );
  const [virtualIpv4, setVirtualIpv4] = useState("");
  const [latencyFirst, setLatencyFirst] = useState(true);
  const [enableKcp, setEnableKcp] = useState(false);
  const [privateMode, setPrivateMode] = useState(true);

  const [inviteInput, setInviteInput] = useState("");
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    refreshEasyTierStatus();
  }, []);

  useEffect(() => {
    if (!config) return;
    setNetworkName(config.easytier.network_name || "");
    setPublicNodesText(
      (config.easytier.public_nodes.length > 0
        ? config.easytier.public_nodes
        : ["tcp://public.easytier.top:11010"]
      ).join("\n")
    );
    setVirtualIpv4(config.easytier.virtual_ipv4 || "");
    setLatencyFirst(config.easytier.latency_first);
    setEnableKcp(config.easytier.enable_kcp_proxy);
    setPrivateMode(config.easytier.private_mode);
  }, [config]);

  const mode: NetworkMode = config?.network_mode ?? "easytier";
  const running = easytierStatus?.running ?? false;

  const parseNodes = () =>
    publicNodesText
      .split(/\r?\n/)
      .map((s) => s.trim())
      .filter(Boolean);

  const handleModeChange = async (nextMode: NetworkMode) => {
    if (!config || nextMode === config.network_mode) return;
    if (running && nextMode !== "easytier") {
      await toggleEasyTier(false);
    }
    const ok = await saveConfig({ ...config, network_mode: nextMode });
    if (ok) {
      await refreshDevices();
    }
  };

  const handleGenerateRoom = async () => {
    try {
      if (!isTauriRuntime()) {
        setNetworkName("rhine-demo01");
        setNetworkSecret("DemoSecretKey-2026");
        setShowSecret(true);
        pushToast("success", "已生成示例房间名与高强度密钥");
        return;
      }
      const gen = await api.generateEasyTierRoom();
      setNetworkName(gen.network_name);
      setNetworkSecret(gen.network_secret);
      setShowSecret(true);
      const saved = await api.saveEasyTierConfig({
        networkName: gen.network_name,
        networkSecret: gen.network_secret,
        publicNodes: parseNodes(),
        virtualIpv4,
        latencyFirst,
        enableKcpProxy: enableKcp,
        privateMode,
        enabled: config?.easytier.enabled ?? false,
      });
      applyConfig(saved);
      await refreshEasyTierStatus();
      try {
        await navigator.clipboard.writeText(gen.invite_code);
        pushToast(
          "success",
          `已创建房间 ${gen.network_name}，组网口令已自动复制到剪贴板`
        );
      } catch {
        pushToast("success", `已创建房间 ${gen.network_name}，请保存并复制口令给另一台设备`);
      }
    } catch (err) {
      pushToast("error", `生成房间失败: ${String(err)}`);
    }
  };

  const handleCopyInvite = async () => {
    try {
      const code = isTauriRuntime()
        ? await api.exportEasyTierInvite()
        : `rhinelink-et://demo-${networkName || "room"}`;
      await navigator.clipboard.writeText(code);
      pushToast("success", "组网口令已复制到剪贴板，在另一台电脑粘贴即可加入同一内网");
    } catch (err) {
      pushToast("error", `导出组网口令失败: ${String(err)}`);
    }
  };

  const handleImportInvite = async () => {
    const trimmed = inviteInput.trim();
    if (!trimmed) {
      pushToast("warn", "请先粘贴对方复制的 rhinelink-et:// 组网口令");
      return;
    }
    setBusy(true);
    try {
      if (isTauriRuntime()) {
        const saved = await api.importEasyTierInvite(trimmed);
        applyConfig(saved);
        setInviteInput("");
        setNetworkSecret("");
        await refreshEasyTierStatus();
        pushToast("success", `已导入房间「${saved.easytier.network_name}」，正在启动组网...`);
        await toggleEasyTier(true);
      } else {
        setInviteInput("");
        pushToast("success", "已导入示例组网口令");
      }
    } catch (err) {
      pushToast("error", `导入口令失败: ${String(err)}`);
    } finally {
      setBusy(false);
    }
  };

  const handleSaveAndToggle = async (startAfter: boolean) => {
    setBusy(true);
    try {
      if (isTauriRuntime()) {
        const saved = await api.saveEasyTierConfig({
          networkName,
          networkSecret: networkSecret || undefined,
          publicNodes: parseNodes(),
          virtualIpv4,
          latencyFirst,
          enableKcpProxy: enableKcp,
          privateMode,
          enabled: startAfter || running,
        });
        applyConfig(saved);
        setNetworkSecret("");
        await refreshEasyTierStatus();
        if (startAfter) {
          await toggleEasyTier(true);
        } else {
          pushToast("success", "EasyTier 组网配置已保存（密钥已通过 DPAPI 加密）");
        }
      } else {
        pushToast("success", "EasyTier 配置已保存");
      }
    } catch (err) {
      pushToast("error", `保存失败: ${String(err)}`);
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="mx-auto max-w-4xl space-y-6">
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div>
          <h1 className="text-[20px] font-bold tracking-tight text-ink-900">
            虚拟组网与免装穿透
          </h1>
          <p className="mt-0.5 text-xs text-ink-500">
            内置 EasyTier 绿色免装引擎，无需安装 Tailscale 亦无需注册账号；关闭软件自动清理虚拟网卡
          </p>
        </div>

        {mode === "easytier" && (
          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={() => refreshEasyTierStatus()}
              className="inline-flex items-center gap-1.5 rounded-xl border border-chrome-300 bg-white px-3 py-2 text-xs font-medium text-ink-700 transition hover:bg-chrome-100"
            >
              <RefreshCw className="h-3.5 w-3.5" strokeWidth={1.75} />
              刷新状态
            </button>
            <button
              type="button"
              disabled={busy}
              onClick={() =>
                running ? toggleEasyTier(false) : handleSaveAndToggle(true)
              }
              className={`inline-flex items-center gap-1.5 rounded-xl px-4 py-2 text-xs font-semibold transition disabled:opacity-50 ${
                running
                  ? "border border-rose-200 bg-rose-50 text-rose-600 hover:bg-rose-100"
                  : "bg-brand-600 text-white hover:bg-brand-700"
              }`}
            >
              <Power className="h-3.5 w-3.5" strokeWidth={1.75} />
              {running ? "断开组网" : "启动 EasyTier 组网"}
            </button>
          </div>
        )}
      </div>

      {/* Mode Switcher */}
      <div className="grid grid-cols-1 gap-3 md:grid-cols-3">
        {(
          [
            {
              id: "easytier" as NetworkMode,
              title: "EasyTier 内置绿色版",
              badge: "默认推荐",
              desc: "免安装第三方软件、免注册账号，双方输入同一口令即可跨公网 P2P 打洞直连",
            },
            {
              id: "direct" as NetworkMode,
              title: "局域网 / 手动直连",
              badge: "零 UAC",
              desc: "不创建虚拟网卡，适用于同局域网、校园网、或已有 WireGuard/ZeroTier/IPv6 环境",
            },
            {
              id: "tailscale" as NetworkMode,
              title: "Tailscale 兼容模式",
              badge: "可选",
              desc: "如果电脑已安装并登录 Tailscale，可随时切回使用现有 Tailnet 设备列表",
            },
          ] as const
        ).map((item) => {
          const active = mode === item.id;
          return (
            <button
              key={item.id}
              type="button"
              onClick={() => handleModeChange(item.id)}
              className={`rounded-2xl border p-4 text-left transition ${
                active
                  ? "border-brand-500 bg-brand-50/60 shadow-card"
                  : "border-chrome-200 bg-white hover:border-chrome-300"
              }`}
            >
              <div className="flex items-center justify-between gap-2">
                <span className="text-sm font-semibold text-ink-900">
                  {item.title}
                </span>
                <span
                  className={`rounded-full px-2 py-0.5 text-[10px] font-medium ${
                    active
                      ? "bg-brand-600 text-white"
                      : "bg-chrome-100 text-ink-500"
                  }`}
                >
                  {item.badge}
                </span>
              </div>
              <p className="mt-1.5 text-xs leading-relaxed text-ink-500">
                {item.desc}
              </p>
            </button>
          );
        })}
      </div>

      {mode === "easytier" && (
        <>
          {/* Live Telemetry Cards */}
          <div className="grid grid-cols-1 gap-4 md:grid-cols-3">
            <div className="rounded-2xl border border-chrome-200 bg-chrome-50/70 p-4">
              <div className="text-xs font-medium text-ink-500">本机虚拟 IP</div>
              <div className="mt-1.5 flex items-center gap-2 font-mono text-sm font-semibold text-brand-600">
                <span
                  className={`h-2 w-2 rounded-full ${
                    running && easytierStatus?.virtual_ipv4
                      ? "bg-emerald-500"
                      : running
                      ? "bg-amber-400"
                      : "bg-chrome-400"
                  }`}
                />
                {easytierStatus?.virtual_ipv4 ?? (running ? "DHCP 分配中..." : "未连接")}
              </div>
              <div className="mt-1 text-[11px] text-ink-400">
                {easytierStatus?.version ?? "内置 EasyTier 绿色核心"}
              </div>
            </div>

            <div className="rounded-2xl border border-chrome-200 bg-chrome-50/70 p-4">
              <div className="text-xs font-medium text-ink-500">NAT 穿透类型</div>
              <div className="mt-1.5 font-mono text-sm font-semibold text-ink-900">
                {easytierStatus?.nat_type ?? "Unknown"}
              </div>
              <div className="mt-1 text-[11px] text-ink-500">
                当前房间在线节点：{easytierStatus?.peer_count ?? 0} 台
              </div>
            </div>

            <div className="rounded-2xl border border-chrome-200 bg-chrome-50/70 p-4">
              <div className="text-xs font-medium text-ink-500">房间密钥状态</div>
              <div className="mt-1.5 flex items-center gap-1.5 text-sm font-semibold text-ink-900">
                {easytierStatus?.has_secret ? (
                  <>
                    <CheckCircle2 className="h-4 w-4 text-emerald-600" />
                    已通过 DPAPI 加密保存
                  </>
                ) : (
                  <span className="text-amber-700">尚未设置房间密钥</span>
                )}
              </div>
              <div className="mt-1 text-[11px] text-ink-500">
                AES-GCM 端到端加密 · 不替陌生网络转发流量
              </div>
            </div>
          </div>

          {/* 1-Click Invite Pair Card */}
          <div className="rounded-2xl border border-brand-100 bg-brand-50/50 p-5">
            <div className="flex flex-wrap items-center justify-between gap-3">
              <div>
                <h2 className="flex items-center gap-2 text-sm font-semibold text-ink-900">
                  <Globe className="h-4 w-4 text-brand-600" strokeWidth={1.75} />
                  双机 5 秒快速配对（房间口令）
                </h2>
                <p className="mt-0.5 text-xs text-ink-500">
                  第一台电脑点击「生成随机房间」并复制口令，第二台电脑粘贴即可直连进同一加密私网
                </p>
              </div>
              <div className="flex flex-wrap items-center gap-2">
                <button
                  type="button"
                  onClick={handleGenerateRoom}
                  className="inline-flex items-center gap-1.5 rounded-xl bg-brand-600 px-3.5 py-2 text-xs font-semibold text-white transition hover:bg-brand-700"
                >
                  <Dices className="h-3.5 w-3.5" strokeWidth={1.75} />
                  生成随机房间
                </button>
                <button
                  type="button"
                  onClick={handleCopyInvite}
                  className="inline-flex items-center gap-1.5 rounded-xl border border-brand-200 bg-white px-3.5 py-2 text-xs font-medium text-brand-700 transition hover:bg-brand-50"
                >
                  <Copy className="h-3.5 w-3.5" strokeWidth={1.75} />
                  复制组网口令
                </button>
              </div>
            </div>

            <div className="mt-4 flex flex-wrap gap-2">
              <input
                value={inviteInput}
                onChange={(e) => setInviteInput(e.target.value)}
                placeholder="粘贴另一台电脑复制的 rhinelink-et://... 组网口令"
                className="min-w-[260px] flex-1 rounded-xl border border-chrome-300 bg-white px-3 py-2 font-mono text-xs text-ink-900 placeholder:text-ink-400 focus:border-brand-500 focus:outline-none"
              />
              <button
                type="button"
                disabled={busy}
                onClick={handleImportInvite}
                className="inline-flex items-center gap-1.5 rounded-xl bg-ink-900 px-4 py-2 text-xs font-semibold text-white transition hover:bg-ink-700 disabled:opacity-50"
              >
                <ClipboardPaste className="h-3.5 w-3.5" strokeWidth={1.75} />
                粘贴口令并加入
              </button>
            </div>
          </div>

          {/* Room & Relay Settings */}
          <div className="rounded-2xl border border-chrome-200 bg-white p-5 shadow-card">
            <h2 className="text-sm font-semibold text-ink-900">
              房间与打洞参数设置
            </h2>

            <div className="mt-4 grid grid-cols-1 gap-4 md:grid-cols-2">
              <div>
                <label className="mb-1 block text-xs font-medium text-ink-700">
                  组网房间名（双端保持一致）
                </label>
                <input
                  value={networkName}
                  onChange={(e) => setNetworkName(e.target.value)}
                  placeholder="例如 rhine-home702"
                  className="w-full rounded-xl border border-chrome-300 bg-chrome-50 px-3 py-2 font-mono text-xs text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
                />
              </div>

              <div>
                <label className="mb-1 block text-xs font-medium text-ink-700">
                  房间密钥（{easytierStatus?.has_secret ? "留空保持现有密钥" : "至少 6 位"}）
                </label>
                <div className="relative">
                  <input
                    type={showSecret ? "text" : "password"}
                    value={networkSecret}
                    onChange={(e) => setNetworkSecret(e.target.value)}
                    placeholder={
                      easytierStatus?.has_secret
                        ? "已加密保存（输入新密钥可覆盖）"
                        : "请输入房间密钥"
                    }
                    className="w-full rounded-xl border border-chrome-300 bg-chrome-50 py-2 pl-3 pr-9 font-mono text-xs text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
                  />
                  <button
                    type="button"
                    onClick={() => setShowSecret((v) => !v)}
                    aria-label={showSecret ? "隐藏密钥" : "显示密钥"}
                    className="absolute right-2.5 top-1/2 -translate-y-1/2 text-ink-400 hover:text-ink-700"
                  >
                    {showSecret ? (
                      <EyeOff className="h-3.5 w-3.5" />
                    ) : (
                      <Eye className="h-3.5 w-3.5" />
                    )}
                  </button>
                </div>
              </div>

              <div>
                <label className="mb-1 block text-xs font-medium text-ink-700">
                  虚拟 IPv4（留空自动 DHCP 分配 10.126.126.x）
                </label>
                <input
                  value={virtualIpv4}
                  onChange={(e) => setVirtualIpv4(e.target.value)}
                  placeholder="留空自动分配，或填 10.126.126.10/24"
                  className="w-full rounded-xl border border-chrome-300 bg-chrome-50 px-3 py-2 font-mono text-xs text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
                />
              </div>

              <div>
                <label className="mb-1 block text-xs font-medium text-ink-700">
                  公共打洞 / 中继节点（每行一个，支持自建）
                </label>
                <textarea
                  rows={2}
                  value={publicNodesText}
                  onChange={(e) => setPublicNodesText(e.target.value)}
                  className="w-full rounded-xl border border-chrome-300 bg-chrome-50 px-3 py-2 font-mono text-xs text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
                />
              </div>
            </div>

            <div className="mt-4 flex flex-wrap gap-5 border-t border-chrome-200 pt-4 text-xs text-ink-700">
              <label className="flex items-center gap-2">
                <input
                  type="checkbox"
                  checked={latencyFirst}
                  onChange={(e) => setLatencyFirst(e.target.checked)}
                  className="accent-brand-600"
                />
                低延迟优先路由（游戏串流推荐）
              </label>
              <label className="flex items-center gap-2">
                <input
                  type="checkbox"
                  checked={privateMode}
                  onChange={(e) => setPrivateMode(e.target.checked)}
                  className="accent-brand-600"
                />
                私有安全模式（严格验证密钥，不替陌生网络转发）
              </label>
              <label className="flex items-center gap-2">
                <input
                  type="checkbox"
                  checked={enableKcp}
                  onChange={(e) => setEnableKcp(e.target.checked)}
                  className="accent-brand-600"
                />
                启用 KCP 代理（弱网高丢包 Wi-Fi 可选）
              </label>
            </div>

            <div className="mt-5 flex flex-wrap items-center justify-between gap-3 border-t border-chrome-200 pt-4">
              <span className="inline-flex items-center gap-1.5 text-[11px] text-ink-500">
                <ShieldCheck className="h-3.5 w-3.5 text-emerald-600" />
                首次启动需一次 UAC 授权加载 Wintun 虚拟网卡；停止或退出软件时自动销毁，无后台残留
              </span>
              <div className="flex items-center gap-2">
                <button
                  type="button"
                  disabled={busy}
                  onClick={() => handleSaveAndToggle(false)}
                  className="inline-flex items-center gap-1.5 rounded-xl border border-chrome-300 bg-white px-4 py-2 text-xs font-medium text-ink-700 transition hover:bg-chrome-100 disabled:opacity-50"
                >
                  <Save className="h-3.5 w-3.5" strokeWidth={1.75} />
                  仅保存配置
                </button>
                <button
                  type="button"
                  disabled={busy}
                  onClick={() => handleSaveAndToggle(true)}
                  className="inline-flex items-center gap-1.5 rounded-xl bg-brand-600 px-4 py-2 text-xs font-semibold text-white transition hover:bg-brand-700 disabled:opacity-50"
                >
                  <Wifi className="h-3.5 w-3.5" strokeWidth={1.75} />
                  保存并立即连接
                </button>
              </div>
            </div>
          </div>
        </>
      )}

      {mode === "direct" && (
        <div className="rounded-2xl border border-chrome-200 bg-chrome-50/70 p-6 text-xs leading-relaxed text-ink-700">
          <div className="text-sm font-semibold text-ink-900">
            已切换至「局域网 / 手动直连」模式
          </div>
          <p className="mt-1.5 text-ink-500">
            此模式完全零 UAC、零虚拟网卡驱动。请前往左侧「全部设备」点击「手动添加设备」，输入同局域网或已有私网的被控端 IP（例如{" "}
            <code className="rounded bg-white px-1.5 py-0.5 font-mono text-brand-700">
              192.168.1.50
            </code>
            ）即可一键串流、剪贴板同步与文件传输。
          </p>
        </div>
      )}

      {mode === "tailscale" && (
        <div className="rounded-2xl border border-chrome-200 bg-chrome-50/70 p-6 text-xs leading-relaxed text-ink-700">
          <div className="text-sm font-semibold text-ink-900">
            已切换至「Tailscale 兼容」模式
          </div>
          <p className="mt-1.5 text-ink-500">
            RhineLink 将自动读取本机已安装的 Tailscale 客户端状态与 100.x 设备列表。如果您不想单独安装 Tailscale，随时可切回上方的「EasyTier 内置绿色版」。
          </p>
        </div>
      )}
    </div>
  );
}
