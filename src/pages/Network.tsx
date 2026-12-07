import { useEffect, useState } from "react";
import {
  AlertTriangle,
  ClipboardPaste,
  Copy,
  Dices,
  Eye,
  EyeOff,
  Power,
  RotateCcw,
} from "lucide-react";
import {
  api,
  DEFAULT_EASYTIER_PUBLIC_NODES,
  isTauriRuntime,
  type NetworkMode,
} from "@/api/tauri";
import { useAppStore } from "@/stores/appStore";
import {
  Card,
  Disclosure,
  PageHeader,
  Pill,
  SegmentedControl,
  SettingRow,
  SpringButton,
  Switch,
  type SegmentOption,
} from "@/components/ui";

const MODE_OPTIONS: ReadonlyArray<SegmentOption<NetworkMode>> = [
  { value: "easytier", label: "EasyTier" },
  { value: "direct", label: "局域网" },
  { value: "tailscale", label: "Tailscale" },
];

const MODE_HINT: Record<NetworkMode, string> = {
  easytier: "免安装、免账号，口令即连",
  direct: "同局域网直连，无需虚拟网卡",
  tailscale: "复用已安装的 Tailscale",
};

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
    DEFAULT_EASYTIER_PUBLIC_NODES.join("\n")
  );
  const [virtualIpv4, setVirtualIpv4] = useState("");
  const [latencyFirst, setLatencyFirst] = useState(true);
  const [enableKcp, setEnableKcp] = useState(false);
  const [privateMode, setPrivateMode] = useState(false);

  const [inviteInput, setInviteInput] = useState("");
  const [busy, setBusy] = useState(false);

  const mode: NetworkMode = config?.network_mode ?? "easytier";
  const running = easytierStatus?.running ?? false;
  const hasVirtualIp = Boolean(easytierStatus?.virtual_ipv4);
  const connectors = easytierStatus?.connectors ?? [];
  const connectedCount = connectors.filter((c) => c.status === "connected").length;
  const stalled = running && !hasVirtualIp && connectedCount === 0;

  useEffect(() => {
    refreshEasyTierStatus();
  }, []);

  useEffect(() => {
    if (mode !== "easytier" || !running) return;
    const timer = window.setInterval(
      () => refreshEasyTierStatus(),
      hasVirtualIp ? 5000 : 2000
    );
    return () => window.clearInterval(timer);
  }, [mode, running, hasVirtualIp, refreshEasyTierStatus]);

  useEffect(() => {
    if (!config) return;
    setNetworkName(config.easytier.network_name || "");
    setPublicNodesText(
      (config.easytier.public_nodes.length > 0
        ? config.easytier.public_nodes
        : DEFAULT_EASYTIER_PUBLIC_NODES
      ).join("\n")
    );
    setVirtualIpv4(config.easytier.virtual_ipv4 || "");
    setLatencyFirst(config.easytier.latency_first);
    setEnableKcp(config.easytier.enable_kcp_proxy);
    setPrivateMode(config.easytier.private_mode);
  }, [config]);

  const parseNodes = () =>
    publicNodesText
      .split(/\r?\n/)
      .map((s) => s.trim())
      .filter(Boolean);

  const handleModeChange = async (nextMode: NetworkMode) => {
    if (!config || nextMode === config.network_mode) return;
    if (running && nextMode !== "easytier") await toggleEasyTier(false);
    if (await saveConfig({ ...config, network_mode: nextMode })) {
      await refreshDevices();
    }
  };

  const handleGenerateRoom = async () => {
    try {
      if (!isTauriRuntime()) {
        setNetworkName("rhine-demo01");
        setNetworkSecret("DemoSecretKey-2026");
        setShowSecret(true);
        pushToast("success", "已生成示例房间");
        return;
      }
      const gen = await api.generateEasyTierRoom();
      setNetworkName(gen.network_name);
      setNetworkSecret(gen.network_secret);
      setShowSecret(true);
      applyConfig(
        await api.saveEasyTierConfig({
          networkName: gen.network_name,
          networkSecret: gen.network_secret,
          publicNodes: parseNodes(),
          virtualIpv4,
          latencyFirst,
          enableKcpProxy: enableKcp,
          privateMode,
          enabled: config?.easytier.enabled ?? false,
        })
      );
      await refreshEasyTierStatus();
      try {
        await navigator.clipboard.writeText(gen.invite_code);
        pushToast("success", `房间 ${gen.network_name} 已创建，口令已复制`);
      } catch {
        pushToast("success", `房间 ${gen.network_name} 已创建`);
      }
    } catch (err) {
      pushToast("error", String(err));
    }
  };

  const handleCopyInvite = async () => {
    try {
      const code = isTauriRuntime()
        ? await api.exportEasyTierInvite()
        : `rhinelink-et://demo-${networkName || "room"}`;
      await navigator.clipboard.writeText(code);
      pushToast("success", "口令已复制");
    } catch (err) {
      pushToast("error", String(err));
    }
  };

  const handleImportInvite = async () => {
    const trimmed = inviteInput.trim();
    if (!trimmed) {
      pushToast("warn", "请先粘贴口令");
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
        pushToast("success", `已加入 ${saved.easytier.network_name}`);
        await toggleEasyTier(true);
      } else {
        setInviteInput("");
        pushToast("success", "已导入口令");
      }
    } catch (err) {
      pushToast("error", String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleSaveAndToggle = async (
    startAfter: boolean,
    override?: { publicNodes?: string[]; privateMode?: boolean }
  ) => {
    setBusy(true);
    try {
      if (isTauriRuntime()) {
        applyConfig(
          await api.saveEasyTierConfig({
            networkName,
            networkSecret: networkSecret || undefined,
            publicNodes: override?.publicNodes ?? parseNodes(),
            virtualIpv4,
            latencyFirst,
            enableKcpProxy: enableKcp,
            privateMode: override?.privateMode ?? privateMode,
            enabled: startAfter || running,
          })
        );
        setNetworkSecret("");
        await refreshEasyTierStatus();
        if (startAfter) await toggleEasyTier(true);
        else pushToast("success", "已保存");
      } else {
        pushToast("success", "已保存");
      }
    } catch (err) {
      pushToast("error", String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleRestoreNodes = async (reconnect: boolean) => {
    setPublicNodesText(DEFAULT_EASYTIER_PUBLIC_NODES.join("\n"));
    setPrivateMode(false);
    if (reconnect) {
      await handleSaveAndToggle(true, {
        publicNodes: DEFAULT_EASYTIER_PUBLIC_NODES,
        privateMode: false,
      });
    }
  };

  return (
    <div className="mx-auto max-w-[760px] space-y-5">
      <PageHeader title="虚拟组网" />

      <div className="space-y-2">
        <SegmentedControl
          options={MODE_OPTIONS}
          value={mode}
          onChange={handleModeChange}
          className="w-full"
          ariaLabel="组网模式"
        />
        <p className="px-1 text-caption text-ink-400">{MODE_HINT[mode]}</p>
      </div>

      {mode === "easytier" && (
        <>
          {/* 状态条：IP · NAT · 在线数 + 单个主开关（水平卡片用 Card，不触发 .inset-group 顶边线） */}
          <Card className="flex flex-wrap items-center gap-x-6 gap-y-3 px-4 py-3.5">
            <div className="flex min-w-0 items-center gap-2">
              <span
                className={`h-2 w-2 shrink-0 rounded-full ${
                  hasVirtualIp
                    ? "bg-system-green"
                    : running
                    ? "bg-system-amber"
                    : "bg-chrome-400"
                }`}
              />
              <span className="truncate font-mono text-body text-ink-900 tabular-nums">
                {easytierStatus?.virtual_ipv4 ??
                  (running ? "等待节点连通..." : "未连接")}
              </span>
            </div>
            <span className="text-body text-ink-500">
              {easytierStatus?.nat_type ?? "—"}
            </span>
            <span className="text-body text-ink-500 tabular-nums">
              在线 {easytierStatus?.peer_count ?? 0} 台
            </span>
            <div className="ml-auto">
              <SpringButton
                variant={running ? "secondary" : "primary"}
                disabled={busy}
                onClick={() =>
                  running ? toggleEasyTier(false) : handleSaveAndToggle(true)
                }
              >
                <Power className="h-3.5 w-3.5" strokeWidth={2} />
                {running ? "断开" : "连接"}
              </SpringButton>
            </div>
          </Card>

          {/* 仅在运行中但 0 节点连通时浮出提示条 */}
          {stalled && (
            <div className="flex flex-wrap items-center gap-3 rounded-group bg-system-amber/12 px-4 py-3">
              <AlertTriangle
                className="h-4 w-4 shrink-0 text-[#B26A00]"
                strokeWidth={2}
              />
              <span className="min-w-0 flex-1 text-body text-[#B26A00]">
                尚未连通任何节点，无法分配虚拟 IP
              </span>
              <SpringButton
                variant="primary"
                size="sm"
                disabled={busy}
                onClick={() => handleRestoreNodes(true)}
              >
                <RotateCcw className="h-3 w-3" strokeWidth={2} />
                恢复推荐节点
              </SpringButton>
            </div>
          )}

          {running && connectors.length > 0 && (
            <div className="flex flex-wrap gap-1.5">
              {connectors.map((c) => (
                <Pill
                  key={c.url}
                  tone={
                    c.status === "connected"
                      ? "green"
                      : c.status === "connecting"
                      ? "amber"
                      : "red"
                  }
                  title={c.url}
                  className="font-mono"
                >
                  {c.url.replace(/^tcp:\/\//, "").split(":")[0]}
                  {" · "}
                  {c.status === "connected"
                    ? "已连接"
                    : c.status === "connecting"
                    ? "连接中"
                    : "未连通"}
                </Pill>
              ))}
            </div>
          )}

          {/* 快速组网：生成 / 复制 + 单个输入框与加入 */}
          <Card className="space-y-3 px-4 py-4">
            <div className="flex flex-wrap items-center gap-2">
              <SpringButton variant="primary" onClick={handleGenerateRoom}>
                <Dices className="h-3.5 w-3.5" strokeWidth={2} />
                生成房间
              </SpringButton>
              <SpringButton variant="secondary" onClick={handleCopyInvite}>
                <Copy className="h-3.5 w-3.5" strokeWidth={2} />
                复制口令
              </SpringButton>
            </div>
            <div className="flex gap-2">
              <input
                value={inviteInput}
                onChange={(e) => setInviteInput(e.target.value)}
                placeholder="粘贴 rhinelink-et:// 口令"
                className="h-8 min-w-0 flex-1 rounded-control bg-chrome-100 px-2.5 font-mono text-body text-ink-900 placeholder:text-ink-300 focus:bg-white"
              />
              <SpringButton
                variant="secondary"
                disabled={busy}
                onClick={handleImportInvite}
              >
                <ClipboardPaste className="h-3.5 w-3.5" strokeWidth={2} />
                加入
              </SpringButton>
            </div>
          </Card>

          {/* 高级参数默认折叠（flush 模式避免双层白卡套框） */}
          <Disclosure
            title="高级配置"
            summary={networkName || "房间、节点与路由"}
            flush
          >
            <SettingRow label="房间名">
              <input
                value={networkName}
                onChange={(e) => setNetworkName(e.target.value)}
                placeholder="rhine-home702"
                className="h-8 w-44 rounded-control bg-chrome-100 px-2.5 font-mono text-body text-ink-900 placeholder:text-ink-300 focus:bg-white"
              />
            </SettingRow>
            <SettingRow
              label="房间密钥"
              hint={easytierStatus?.has_secret ? "已保存，留空不改" : undefined}
            >
              <div className="relative">
                <input
                  type={showSecret ? "text" : "password"}
                  value={networkSecret}
                  onChange={(e) => setNetworkSecret(e.target.value)}
                  placeholder="••••••"
                  className="h-8 w-44 rounded-control bg-chrome-100 pl-2.5 pr-7 font-mono text-body text-ink-900 placeholder:text-ink-300 focus:bg-white"
                />
                <button
                  type="button"
                  onClick={() => setShowSecret((v) => !v)}
                  aria-label={showSecret ? "隐藏" : "显示"}
                  className="press absolute right-1.5 top-1/2 -translate-y-1/2 text-ink-400 hover:text-ink-700"
                >
                  {showSecret ? (
                    <EyeOff className="h-3.5 w-3.5" strokeWidth={2} />
                  ) : (
                    <Eye className="h-3.5 w-3.5" strokeWidth={2} />
                  )}
                </button>
              </div>
            </SettingRow>
            <SettingRow label="静态 IP" hint="留空自动分配">
              <input
                value={virtualIpv4}
                onChange={(e) => setVirtualIpv4(e.target.value)}
                placeholder="10.126.126.10/24"
                className="h-8 w-44 rounded-control bg-chrome-100 px-2.5 font-mono text-body text-ink-900 placeholder:text-ink-300 focus:bg-white"
              />
            </SettingRow>
            <SettingRow label="低延迟路由">
              <Switch checked={latencyFirst} onChange={setLatencyFirst} />
            </SettingRow>
            <SettingRow label="KCP 代理" hint="弱网高丢包">
              <Switch checked={enableKcp} onChange={setEnableKcp} />
            </SettingRow>
            <SettingRow label="私服模式" hint="拒绝一切公共节点">
              <Switch checked={privateMode} onChange={setPrivateMode} />
            </SettingRow>
            <div className="space-y-2 px-3.5 py-3">
              <div className="flex items-center justify-between">
                <span className="text-body text-ink-900">公共节点</span>
                <button
                  type="button"
                  onClick={() => handleRestoreNodes(false)}
                  className="press text-caption text-brand-600"
                >
                  恢复推荐
                </button>
              </div>
              <textarea
                rows={4}
                value={publicNodesText}
                onChange={(e) => setPublicNodesText(e.target.value)}
                className="w-full rounded-control bg-chrome-100 p-2.5 font-mono text-caption text-ink-900 focus:bg-white"
              />
            </div>
            <div className="flex justify-end px-3.5 py-3">
              <SpringButton
                variant="primary"
                disabled={busy}
                onClick={() => handleSaveAndToggle(false)}
              >
                保存
              </SpringButton>
            </div>
          </Disclosure>
        </>
      )}

      {mode === "direct" && (
        <Card className="px-4 py-4">
          <p className="text-body text-ink-500">
            在「全部设备」点击「添加」，填入同局域网的被控端 IP 即可。
          </p>
        </Card>
      )}

      {mode === "tailscale" && (
        <Card className="px-4 py-4">
          <p className="text-body text-ink-500">
            自动读取本机 Tailscale 的 100.x 设备列表。
          </p>
        </Card>
      )}
    </div>
  );
}
