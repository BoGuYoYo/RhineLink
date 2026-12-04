import { useState } from "react";
import { useNavigate } from "react-router-dom";
import {
  Briefcase,
  FolderSync,
  Gamepad2,
  KeyRound,
  Lock,
  Monitor,
  Power,
  RefreshCw,
  RotateCw,
  SlidersHorizontal,
  Sparkles,
  Wifi,
} from "lucide-react";
import { api, type TsPeer } from "@/api/tauri";
import { LatencyBadge } from "@/components/LatencyBadge";
import { useAppStore } from "@/stores/appStore";

export function Devices() {
  const navigate = useNavigate();
  const {
    tailscale,
    config,
    loadingDevices,
    refreshDevices,
    connect,
    pushToast,
    saveConfig,
  } = useAppStore();

  const [pingMap, setPingMap] = useState<Record<string, number | null>>({});
  const [trustDialog, setTrustDialog] = useState<{
    hostIp: string;
    hostName: string;
    code: string;
  } | null>(null);
  const [wolModal, setWolModal] = useState<{
    name: string;
    ts_ip: string;
    mac: string;
    wol_relay: string;
  } | null>(null);

  const peers = tailscale?.peers ?? [];
  const selfNode = tailscale?.self_node;

  const handleQuickConnect = async (peer: TsPeer, profileId: string) => {
    await connect({
      hostIp: peer.ip4,
      hostName: peer.hostname,
      profileId,
      autoPair: true,
    });
  };

  const handlePing = async (peer: TsPeer) => {
    try {
      const [res, rec] = await api.pingDevice(peer.ip4);
      setPingMap((m) => ({ ...m, [peer.ip4]: res.latency_ms }));
      pushToast(
        res.link.kind === "direct" ? "success" : "warn",
        `${peer.hostname}: ${rec.reason}`
      );
    } catch (err) {
      pushToast("error", `测速失败: ${String(err)}`);
    }
  };

  const handleRequestTrust = async (peer: TsPeer) => {
    try {
      const resp = await api.requestRemoteTrust(peer.ip4);
      setTrustDialog({
        hostIp: peer.ip4,
        hostName: peer.hostname,
        code: resp.verification_code,
      });
    } catch (err) {
      pushToast("error", `发起互信失败（确认对端已运行 RhineLink Host）: ${String(err)}`);
    }
  };

  const handleRemotePower = async (
    peer: TsPeer,
    action: "lock" | "sleep" | "restart" | "shutdown"
  ) => {
    if (action === "restart" || action === "shutdown") {
      const label = action === "restart" ? "重启" : "关机";
      if (!window.confirm(`确定要对远程主机 ${peer.hostname} 执行「${label}」吗？`)) {
        return;
      }
    }
    try {
      await api.remotePower(peer.ip4, action);
      pushToast("success", `已向 ${peer.hostname} 发送 ${action} 指令`);
    } catch (err) {
      pushToast("error", String(err));
    }
  };

  const openWolDialog = (peer: TsPeer) => {
    const saved = config?.devices.find((d) => d.ts_ip === peer.ip4);
    setWolModal({
      name: peer.hostname,
      ts_ip: peer.ip4,
      mac: saved?.mac || peer.rhinelink?.mac_address || "",
      wol_relay: saved?.wol_relay || "",
    });
  };

  const handleSendWol = async () => {
    if (!wolModal) return;
    try {
      if (config) {
        const nextDevices = [
          ...config.devices.filter((d) => d.ts_ip !== wolModal.ts_ip),
          {
            name: wolModal.name,
            ts_ip: wolModal.ts_ip,
            mac: wolModal.mac,
            wol_relay: wolModal.wol_relay,
            last_profile: "office",
            last_connected_at: null,
          },
        ];
        await saveConfig({ ...config, devices: nextDevices });
      }
      await api.wakeHost(wolModal.mac, wolModal.wol_relay || undefined);
      pushToast("success", `已发送 WOL 魔术包至 ${wolModal.mac}`);
      setWolModal(null);
    } catch (err) {
      pushToast("error", String(err));
    }
  };

  return (
    <div className="space-y-6">
      {/* Header */}
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div>
          <h1 className="text-xl font-semibold text-slate-100">Tailscale 组网设备</h1>
          <p className="mt-1 text-xs text-slate-400">
            全程仅通过 Tailscale 100.x 内网连接，自动识别直连/DERP 中继与 RhineLink Host Agent
          </p>
        </div>

        <button
          type="button"
          onClick={() => refreshDevices()}
          disabled={loadingDevices}
          className="inline-flex items-center gap-2 rounded-lg border border-obsidian-600 bg-obsidian-850 px-3.5 py-2 text-xs font-medium text-slate-200 transition hover:border-rhine-amber/50 hover:text-rhine-gold disabled:opacity-50"
        >
          <RefreshCw
            className={`h-3.5 w-3.5 ${loadingDevices ? "animate-spin" : ""}`}
          />
          刷新设备
        </button>
      </div>

      {/* Self summary banner */}
      {selfNode && (
        <div className="flex flex-wrap items-center justify-between gap-4 rounded-xl border border-obsidian-700/80 bg-obsidian-900/90 px-5 py-3.5">
          <div className="flex items-center gap-3.5">
            <div className="flex h-10 w-10 items-center justify-center rounded-lg border border-rhine-cyan/30 bg-rhine-cyan/10 text-rhine-cyan">
              <Monitor className="h-5 w-5" />
            </div>
            <div>
              <div className="flex items-center gap-2">
                <span className="text-sm font-semibold text-slate-100">
                  {selfNode.hostname}
                </span>
                <span className="rounded bg-rhine-cyan/15 px-1.5 py-0.5 text-[10px] font-medium text-rhine-cyan">
                  本机
                </span>
              </div>
              <div className="mt-0.5 font-mono text-xs text-slate-400">
                {selfNode.ip4} · {selfNode.dns_name}
              </div>
            </div>
          </div>
          <div className="flex items-center gap-2 text-xs text-slate-400">
            <span>Tailscale v{tailscale?.version.split("-")[0]}</span>
            <span>·</span>
            <span className="text-rhine-emerald">
              在线节点 {peers.filter((p) => p.online).length}/{peers.length}
            </span>
          </div>
        </div>
      )}

      {/* Peer Grid */}
      {peers.length === 0 ? (
        <div className="rounded-xl border border-dashed border-obsidian-700 bg-obsidian-900/60 p-10 text-center">
          <Wifi className="mx-auto h-8 w-8 text-slate-500" />
          <div className="mt-3 text-sm font-medium text-slate-200">
            当前 Tailnet 中暂无其他设备
          </div>
          <p className="mx-auto mt-1.5 max-w-md text-xs leading-relaxed text-slate-400">
            在另一台电脑（家里游戏机或公司办公机）登录同一 Tailscale 账号并启动 RhineLink 后，设备会自动出现在这里，支持一键免 PIN 连接。
          </p>
        </div>
      ) : (
        <div className="grid grid-cols-1 gap-4 xl:grid-cols-2">
          {peers.map((peer) => {
            const latency = pingMap[peer.ip4] ?? peer.latency_ms;
            const agent = peer.rhinelink;
            const isRelay = peer.link.kind === "relay";

            return (
              <div
                key={peer.id}
                className="flex flex-col justify-between rounded-xl border border-obsidian-700/80 bg-obsidian-900 p-5 transition hover:border-obsidian-600"
              >
                <div>
                  <div className="flex items-start justify-between gap-3">
                    <div>
                      <div className="flex items-center gap-2">
                        <h3 className="text-base font-semibold text-slate-100">
                          {peer.hostname}
                        </h3>
                        <span className="rounded bg-obsidian-800 px-1.5 py-0.5 font-mono text-[10px] uppercase text-slate-400">
                          {peer.os}
                        </span>
                        {agent && (
                          <span
                            className={`inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-[10px] font-medium ${
                              agent.trusted
                                ? "bg-rhine-emerald/15 text-rhine-emerald"
                                : "bg-rhine-amber/15 text-rhine-gold"
                            }`}
                          >
                            <Sparkles className="h-2.5 w-2.5" />
                            {agent.trusted ? "已互信 Agent" : "RhineLink Host"}
                          </span>
                        )}
                      </div>
                      <div className="mt-1 font-mono text-xs text-slate-400">
                        {peer.ip4}
                        {agent?.gpu_name ? ` · ${agent.gpu_name}` : ""}
                      </div>
                    </div>

                    <LatencyBadge
                      online={peer.online}
                      link={peer.link}
                      latencyMs={latency}
                    />
                  </div>

                  {peer.online && isRelay && (
                    <div className="mt-3 rounded-lg border border-rhine-amber/30 bg-rhine-amber/10 px-3 py-2 text-[11px] text-rhine-gold">
                      当前走 DERP 中继，游戏延迟偏高；建议点「测速」尝试打洞或前往「一键诊断」排查 UDP 41641。
                    </div>
                  )}
                </div>

                {/* Primary connect actions */}
                <div className="mt-5 space-y-2.5">
                  <div className="grid grid-cols-3 gap-2">
                    <button
                      type="button"
                      disabled={!peer.online}
                      onClick={() => handleQuickConnect(peer, "office")}
                      className="inline-flex items-center justify-center gap-1.5 rounded-lg border border-rhine-cyan/40 bg-rhine-cyan/10 px-3 py-2 text-xs font-medium text-rhine-cyan transition hover:bg-rhine-cyan/20 disabled:opacity-40"
                    >
                      <Briefcase className="h-3.5 w-3.5" />
                      办公连接
                    </button>
                    <button
                      type="button"
                      disabled={!peer.online}
                      onClick={() => handleQuickConnect(peer, "game")}
                      className="inline-flex items-center justify-center gap-1.5 rounded-lg bg-rhine-amber px-3 py-2 text-xs font-semibold text-obsidian-950 transition hover:bg-rhine-gold disabled:opacity-40"
                    >
                      <Gamepad2 className="h-3.5 w-3.5" />
                      游戏连接
                    </button>
                    <button
                      type="button"
                      disabled={!peer.online}
                      onClick={() =>
                        navigate(`/connect/${encodeURIComponent(peer.ip4)}`, {
                          state: { peer },
                        })
                      }
                      className="inline-flex items-center justify-center gap-1.5 rounded-lg border border-obsidian-600 bg-obsidian-850 px-3 py-2 text-xs font-medium text-slate-200 transition hover:border-slate-500 disabled:opacity-40"
                    >
                      <SlidersHorizontal className="h-3.5 w-3.5" />
                      高级连接
                    </button>
                  </div>

                  {/* Secondary utility actions */}
                  <div className="flex flex-wrap items-center justify-between gap-2 border-t border-obsidian-800 pt-2.5 text-[11px] text-slate-400">
                    <div className="flex flex-wrap items-center gap-2">
                      <button
                        type="button"
                        onClick={() => handlePing(peer)}
                        className="hover:text-rhine-cyan"
                      >
                        测速
                      </button>
                      {agent && !agent.trusted && (
                        <button
                          type="button"
                          onClick={() => handleRequestTrust(peer)}
                          className="inline-flex items-center gap-1 text-rhine-gold hover:underline"
                        >
                          <KeyRound className="h-3 w-3" />
                          建立互信
                        </button>
                      )}
                      <button
                        type="button"
                        onClick={() =>
                          navigate("/transfer", { state: { targetPeer: peer } })
                        }
                        className="inline-flex items-center gap-1 hover:text-slate-100"
                      >
                        <FolderSync className="h-3 w-3" />
                        传文件
                      </button>
                      <button
                        type="button"
                        onClick={() => openWolDialog(peer)}
                        className="hover:text-rhine-emerald"
                      >
                        WOL 唤醒
                      </button>
                    </div>

                    {peer.online && agent?.trusted && (
                      <div className="flex items-center gap-2">
                        <button
                          type="button"
                          title="锁屏"
                          onClick={() => handleRemotePower(peer, "lock")}
                          className="rounded p-1 hover:bg-obsidian-800 hover:text-slate-100"
                        >
                          <Lock className="h-3.5 w-3.5" />
                        </button>
                        <button
                          type="button"
                          title="重启"
                          onClick={() => handleRemotePower(peer, "restart")}
                          className="rounded p-1 hover:bg-obsidian-800 hover:text-rhine-amber"
                        >
                          <RotateCw className="h-3.5 w-3.5" />
                        </button>
                        <button
                          type="button"
                          title="关机"
                          onClick={() => handleRemotePower(peer, "shutdown")}
                          className="rounded p-1 hover:bg-obsidian-800 hover:text-rhine-rose"
                        >
                          <Power className="h-3.5 w-3.5" />
                        </button>
                      </div>
                    )}
                  </div>
                </div>
              </div>
            );
          })}
        </div>
      )}

      {/* Client-side SAS Verification Modal */}
      {trustDialog && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4">
          <div className="w-full max-w-sm rounded-xl border border-rhine-cyan/40 bg-obsidian-900 p-6 text-center">
            <h3 className="text-base font-semibold text-slate-100">
              等待 {trustDialog.hostName} 确认互信
            </h3>
            <p className="mt-1 text-xs text-slate-400">
              请在被控端弹窗核对下方 6 位安全码并点击批准
            </p>
            <div className="my-5 rounded-lg border border-rhine-cyan/30 bg-obsidian-950 py-4 font-mono text-3xl font-bold tracking-[0.35em] text-rhine-cyan">
              {trustDialog.code}
            </div>
            <div className="flex justify-center gap-2">
              <button
                type="button"
                onClick={async () => {
                  const ok = await api.checkRemoteTrust(trustDialog.hostIp);
                  if (ok) {
                    pushToast("success", "互信已生效，现在支持免 PIN 配对与办公增强");
                    setTrustDialog(null);
                    refreshDevices();
                  } else {
                    pushToast("info", "对方尚未点击批准，请稍后再检查");
                  }
                }}
                className="rounded-lg bg-rhine-cyan px-4 py-2 text-xs font-semibold text-obsidian-950"
              >
                检查批准状态
              </button>
              <button
                type="button"
                onClick={() => setTrustDialog(null)}
                className="rounded-lg border border-obsidian-600 px-4 py-2 text-xs text-slate-300"
              >
                关闭
              </button>
            </div>
          </div>
        </div>
      )}

      {/* WOL Modal */}
      {wolModal && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4">
          <div className="w-full max-w-md rounded-xl border border-obsidian-600 bg-obsidian-900 p-6">
            <h3 className="text-base font-semibold text-slate-100">
              远程唤醒 (WOL) · {wolModal.name}
            </h3>
            <p className="mt-1 text-xs text-slate-400">
              魔术包无法跨三层路由直达；跨网段唤醒请填写被控端同局域网的唤醒中继 IP（装有 RhineLink 的常开设备）。
            </p>
            <div className="mt-4 space-y-3 text-xs">
              <div>
                <label className="mb-1 block text-slate-400">目标主机 MAC 地址</label>
                <input
                  value={wolModal.mac}
                  onChange={(e) =>
                    setWolModal({ ...wolModal, mac: e.target.value })
                  }
                  placeholder="AA:BB:CC:DD:EE:FF"
                  className="w-full rounded-lg border border-obsidian-600 bg-obsidian-950 px-3 py-2 font-mono text-slate-100 focus:border-rhine-amber focus:outline-none"
                />
              </div>
              <div>
                <label className="mb-1 block text-slate-400">
                  局域网唤醒中继 Tailscale IP（留空则从本机局域网直发）
                </label>
                <input
                  value={wolModal.wol_relay}
                  onChange={(e) =>
                    setWolModal({ ...wolModal, wol_relay: e.target.value })
                  }
                  placeholder="例如 100.x.y.z（NAS / 软路由 / 同局域网 PC）"
                  className="w-full rounded-lg border border-obsidian-600 bg-obsidian-950 px-3 py-2 font-mono text-slate-100 focus:border-rhine-amber focus:outline-none"
                />
              </div>
            </div>
            <div className="mt-5 flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setWolModal(null)}
                className="rounded-lg border border-obsidian-600 px-4 py-2 text-xs text-slate-300"
              >
                取消
              </button>
              <button
                type="button"
                onClick={handleSendWol}
                className="rounded-lg bg-rhine-amber px-4 py-2 text-xs font-semibold text-obsidian-950"
              >
                保存并发送魔术包
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
