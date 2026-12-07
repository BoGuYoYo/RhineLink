import { useEffect, useMemo, useState } from "react";
import { useNavigate } from "react-router-dom";
import { Monitor, Plus, Wifi } from "lucide-react";
import {
  api,
  isTauriRuntime,
  type ManualPairStatusEvent,
  type Profile,
  type SunshineApp,
  type TsPeer,
} from "@/api/tauri";
import { useAppStore } from "@/stores/appStore";
import { Card, EmptyState, Pill, SpringButton } from "@/components/ui";
import { DeviceDetail, type PowerAction } from "./devices/DeviceDetail";
import { AllDevicesGrid } from "./devices/AllDevicesGrid";
import { PairSheet, type PairWizardState } from "./devices/PairSheet";
import { TrustSheet, type TrustDialogState } from "./devices/TrustSheet";
import { WolSheet, type WolDraft } from "./devices/WolSheet";
import { AddDeviceSheet, type ManualDeviceDraft } from "./devices/AddDeviceSheet";
import { QuickLaunchSheet } from "./devices/QuickLaunchSheet";

const POWER_LABEL: Record<PowerAction, string> = {
  lock: "锁屏",
  sleep: "睡眠",
  restart: "重启",
  shutdown: "关机",
};

export function Devices() {
  const navigate = useNavigate();
  const {
    tailscale,
    config,
    session,
    selectedDeviceIp,
    devicesViewMode,
    selectDevice,
    setDevicesViewMode,
    refreshDevices,
    connect,
    disconnect,
    pushToast,
    saveConfig,
    applyConfig,
    saveProfile,
  } = useAppStore();

  const [pingMap, setPingMap] = useState<Record<string, number | null>>({});
  const [remoteApps, setRemoteApps] = useState<SunshineApp[]>([]);
  const [loadingApps, setLoadingApps] = useState(false);

  const [trustDialog, setTrustDialog] = useState<TrustDialogState | null>(null);
  const [pairWizard, setPairWizard] = useState<PairWizardState | null>(null);
  const [wolDraft, setWolDraft] = useState<WolDraft | null>(null);
  const [addOpen, setAddOpen] = useState(false);
  const [quickOpen, setQuickOpen] = useState(false);

  const peers = tailscale?.peers ?? [];
  const selfNode = tailscale?.self_node;
  const profiles = config?.profile ?? [];
  const defaultProfileId = config?.client.default_profile ?? "office";
  const defaultProfile = profiles.find((p) => p.id === defaultProfileId) ?? profiles[0];

  const activePeer: TsPeer | null = useMemo(() => {
    if (peers.length === 0) return null;
    if (selectedDeviceIp) {
      const found = peers.find((p) => p.ip4 === selectedDeviceIp);
      if (found) return found;
    }
    return peers.find((p) => p.online) ?? peers[0];
  }, [peers, selectedDeviceIp]);

  // 拉取远端 Sunshine 应用（仅在线且已互信）
  useEffect(() => {
    let cancelled = false;
    setRemoteApps([]);
    if (
      !activePeer ||
      !activePeer.online ||
      !activePeer.rhinelink?.trusted ||
      !isTauriRuntime()
    ) {
      return;
    }
    setLoadingApps(true);
    api
      .getRemoteApps(activePeer.ip4)
      .then((apps) => {
        if (!cancelled) setRemoteApps(apps);
      })
      .catch(() => {
        if (!cancelled) setRemoteApps([]);
      })
      .finally(() => {
        if (!cancelled) setLoadingApps(false);
      });
    return () => {
      cancelled = true;
    };
  }, [activePeer?.ip4, activePeer?.online, activePeer?.rhinelink?.trusted]);

  // 互信弹窗打开时轮询批准状态，批准后自动继续连接
  useEffect(() => {
    if (!trustDialog || !isTauriRuntime()) return;
    let cancelled = false;
    const timer = window.setInterval(async () => {
      try {
        const ok = await api.checkRemoteTrust(trustDialog.hostIp);
        if (!ok || cancelled) return;
        const { hostIp, hostName, pendingProfileId } = trustDialog;
        setTrustDialog(null);
        pushToast("success", "互信已生效");
        await refreshDevices();
        if (!pendingProfileId) return;
        const okConn = await connect({
          hostIp,
          hostName,
          profileId: pendingProfileId,
          autoPair: true,
        });
        if (okConn) return;
        const err = useAppStore.getState().lastConnectError ?? "";
        if (
          err.includes("NEED_PAIR_HOST_UNREADY:") ||
          err.includes("NEED_MANUAL_PAIR:")
        ) {
          const peer = (useAppStore.getState().tailscale?.peers ?? []).find(
            (p) => p.ip4 === hostIp
          );
          if (peer) openPairWizardFromError(peer, pendingProfileId, err);
        }
      } catch {
        // 轮询期间的瞬态错误忽略
      }
    }, 2000);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, [trustDialog?.hostIp, trustDialog?.pendingProfileId]);

  // 手动 PIN 配对实时事件
  useEffect(() => {
    if (!isTauriRuntime()) return;
    const unlisten = api.onEvent<ManualPairStatusEvent>("pair://status", (ev) => {
      setPairWizard((prev) => {
        if (!prev || prev.peer.ip4 !== ev.host_ip) return prev;
        if (ev.state === "paired") {
          const { peer, profileId } = prev;
          pushToast("success", `${peer.hostname} 配对成功`);
          window.setTimeout(() => {
            connect({
              hostIp: peer.ip4,
              hostName: peer.hostname,
              profileId,
              autoPair: true,
            });
          }, 300);
          return null;
        }
        return {
          ...prev,
          manualPin: ev.pin || prev.manualPin,
          manualState:
            ev.state === "waiting" ? "waiting" : ev.state === "failed" ? "failed" : "idle",
          manualMessage: ev.message,
        };
      });
    });
    return () => {
      unlisten.then((fn) => fn()).catch(() => {});
    };
  }, []);

  const openPairWizardFromError = (peer: TsPeer, profileId: string, rawErr: string) => {
    const kind = rawErr.includes("NEED_TRUST_OR_PAIR:")
      ? "trust_or_pair"
      : rawErr.includes("NEED_PAIR_HOST_UNREADY:")
      ? "host_unready"
      : "manual_only";
    setPairWizard({
      peer,
      profileId,
      reason: rawErr
        .replace(/^(?:.*?)(NEED_TRUST_OR_PAIR|NEED_PAIR_HOST_UNREADY|NEED_MANUAL_PAIR):/, "")
        .trim(),
      kind,
      manualPin: null,
      manualState: "idle",
      manualMessage: "",
    });
  };

  const handleConnect = async (peer: TsPeer, profileId: string) => {
    if (!peer.online) {
      pushToast("warn", `${peer.hostname} 离线`);
      return;
    }
    const ok = await connect({
      hostIp: peer.ip4,
      hostName: peer.hostname,
      profileId,
      autoPair: true,
    });
    if (!ok) {
      const err = useAppStore.getState().lastConnectError ?? "";
      if (
        err.includes("NEED_TRUST_OR_PAIR:") ||
        err.includes("NEED_PAIR_HOST_UNREADY:") ||
        err.includes("NEED_MANUAL_PAIR:")
      ) {
        openPairWizardFromError(peer, profileId, err);
      }
    }
  };

  const handleStartPin = async (peer: TsPeer, profileId: string) => {
    try {
      if (!isTauriRuntime()) {
        setPairWizard({
          peer,
          profileId,
          reason: "",
          kind: "manual_only",
          manualPin: "4829",
          manualState: "waiting",
          manualMessage: "在被控端打开 localhost:47990/pin 输入",
        });
        return;
      }
      const info = await api.startManualPair(peer.ip4);
      if (!info.pin) {
        setPairWizard(null);
        return;
      }
      setPairWizard((prev) => ({
        peer,
        profileId,
        reason: prev?.reason ?? "",
        kind: prev?.kind ?? "manual_only",
        manualPin: info.pin,
        manualState: "waiting",
        manualMessage: `PIN: ${info.pin}`,
      }));
    } catch (err) {
      pushToast("error", `配对失败: ${String(err)}`);
    }
  };

  const closePairWizard = () => {
    if (isTauriRuntime()) api.cancelManualPair().catch(() => {});
    setPairWizard(null);
  };

  const handleLaunchApp = async (peer: TsPeer, appName: string) => {
    if (!peer.online) return;
    const existing = profiles.find(
      (p) => p.host_app.toLowerCase() === appName.toLowerCase()
    );
    if (existing) {
      await handleConnect(peer, existing.id);
      return;
    }
    const ok = await connect({
      hostIp: peer.ip4,
      hostName: peer.hostname,
      profileId: defaultProfile?.id ?? "office",
      autoPair: true,
      overrides: { host_app: appName },
    });
    if (!ok) {
      const err = useAppStore.getState().lastConnectError ?? "";
      if (
        err.includes("NEED_TRUST_OR_PAIR:") ||
        err.includes("NEED_PAIR_HOST_UNREADY:") ||
        err.includes("NEED_MANUAL_PAIR:")
      ) {
        openPairWizardFromError(peer, defaultProfile?.id ?? "office", err);
      }
    }
  };

  const handlePing = async (peer: TsPeer) => {
    try {
      const [res, rec] = await api.pingDevice(peer.ip4);
      setPingMap((m) => ({ ...m, [peer.ip4]: res.latency_ms }));
      pushToast(res.link.kind === "direct" ? "success" : "warn", rec.reason);
    } catch (err) {
      pushToast("error", `测速失败: ${String(err)}`);
    }
  };

  const handleRequestTrust = async (peer: TsPeer, pendingProfileId?: string) => {
    try {
      const resp = await api.requestRemoteTrust(peer.ip4);
      setPairWizard(null);
      setTrustDialog({
        hostIp: peer.ip4,
        hostName: peer.hostname,
        code: resp.verification_code,
        pendingProfileId,
      });
    } catch (err) {
      pushToast("error", `发起互信失败: ${String(err)}`);
    }
  };

  const handleCheckTrust = async () => {
    if (!trustDialog) return;
    try {
      const ok = await api.checkRemoteTrust(trustDialog.hostIp);
      if (ok) {
        pushToast("success", "互信已生效");
        setTrustDialog(null);
        refreshDevices();
      } else {
        pushToast("info", "对方尚未批准");
      }
    } catch (err) {
      pushToast("error", String(err));
    }
  };

  const handlePower = async (peer: TsPeer, action: PowerAction) => {
    if (
      (action === "restart" || action === "shutdown") &&
      !window.confirm(`对 ${peer.hostname} 执行「${POWER_LABEL[action]}」？`)
    ) {
      return;
    }
    try {
      await api.remotePower(peer.ip4, action);
      pushToast("success", `已发送${POWER_LABEL[action]}指令`);
    } catch (err) {
      pushToast("error", String(err));
    }
  };

  const openWol = (peer: TsPeer) => {
    const saved = config?.devices.find((d) => d.ts_ip === peer.ip4);
    setWolDraft({
      name: peer.hostname,
      ts_ip: peer.ip4,
      mac: saved?.mac || peer.rhinelink?.mac_address || "",
      wol_relay: saved?.wol_relay || "",
    });
  };

  const handleSendWol = async (draft: WolDraft) => {
    try {
      if (config) {
        const existing = config.devices.find((d) => d.ts_ip === draft.ts_ip);
        const nextDevices = [
          {
            ...(existing ?? {
              name: draft.name,
              ts_ip: draft.ts_ip,
              last_profile: "office",
              last_connected_at: null,
            }),
            name: draft.name,
            ts_ip: draft.ts_ip,
            mac: draft.mac.trim(),
            wol_relay: draft.wol_relay.trim(),
            manual: existing?.manual ?? false,
          },
          ...config.devices.filter((d) => d.ts_ip !== draft.ts_ip),
        ];
        await saveConfig({ ...config, devices: nextDevices });
      }
      await api.wakeHost(draft.mac.trim(), draft.wol_relay.trim() || undefined);
      pushToast("success", "已发送唤醒包");
      setWolDraft(null);
    } catch (err) {
      pushToast("error", String(err));
    }
  };

  const handleAddManual = async (draft: ManualDeviceDraft): Promise<boolean> => {
    const name = draft.name.trim();
    const ip = draft.ip.trim();
    if (!name || !ip) {
      pushToast("warn", "请填写名称与 IP");
      return false;
    }
    try {
      if (isTauriRuntime()) {
        applyConfig(await api.addManualDevice(name, ip, draft.mac.trim() || undefined));
        await refreshDevices();
      }
      pushToast("success", `已添加 ${name}`);
      setAddOpen(false);
      return true;
    } catch (err) {
      pushToast("error", String(err));
      return false;
    }
  };

  const handleRemoveManual = async (ip: string, name: string) => {
    try {
      if (isTauriRuntime()) {
        applyConfig(await api.removeManualDevice(ip));
        await refreshDevices();
      }
      pushToast("info", `已移除 ${name}`);
    } catch (err) {
      pushToast("error", String(err));
    }
  };

  const handleAddQuick = async (profile: Profile): Promise<boolean> => {
    if (!profile.name || !profile.host_app) {
      pushToast("warn", "请填写名称与远端应用");
      return false;
    }
    const ok = await saveProfile(profile);
    if (ok) setQuickOpen(false);
    return ok;
  };

  // 空态：组网内没有对端
  if (peers.length === 0) {
    return (
      <div className="mx-auto max-w-3xl space-y-5">
        {selfNode && (
          <Card className="flex items-center gap-3 px-3.5 py-3">
            <span className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg bg-chrome-100 text-ink-500">
              <Monitor className="h-4 w-4" strokeWidth={2} />
            </span>
            <span className="min-w-0 flex-1">
              <span className="flex items-center gap-2">
                <span className="truncate text-body font-medium text-ink-900">
                  {selfNode.hostname}
                </span>
                <Pill tone="brand">本机</Pill>
              </span>
              <span className="block truncate font-mono text-caption text-ink-400 tabular-nums">
                {selfNode.ip4}
              </span>
            </span>
          </Card>
        )}

        <div className="rounded-group bg-white shadow-card">
          <EmptyState
            icon={<Wifi className="h-8 w-8" strokeWidth={1.5} />}
            title={
              config?.network_mode === "easytier"
                ? "还没有其他设备"
                : config?.network_mode === "direct"
                ? "还没有局域网设备"
                : "组网内没有其他设备"
            }
            action={
              <div className="flex flex-wrap justify-center gap-2">
                {config?.network_mode === "easytier" && (
                  <SpringButton variant="primary" onClick={() => navigate("/network")}>
                    去组网
                  </SpringButton>
                )}
                <SpringButton variant="secondary" onClick={() => setAddOpen(true)}>
                  <Plus className="h-3.5 w-3.5" strokeWidth={2} />
                  添加设备
                </SpringButton>
              </div>
            }
          />
        </div>

        <AddDeviceSheet
          open={addOpen}
          onClose={() => setAddOpen(false)}
          onSubmit={handleAddManual}
        />
      </div>
    );
  }

  return (
    <>
      {devicesViewMode === "detail" && activePeer ? (
        <DeviceDetail
          peer={activePeer}
          latency={pingMap[activePeer.ip4] ?? activePeer.latency_ms}
          profiles={profiles}
          defaultProfileId={defaultProfileId}
          remoteApps={remoteApps}
          loadingApps={loadingApps}
          isStreamingHere={
            session.state !== "idle" && session.host_ip === activePeer.ip4
          }
          onConnect={(profileId) => handleConnect(activePeer, profileId)}
          onLaunchApp={(appName) => handleLaunchApp(activePeer, appName)}
          onDisconnect={(quit) => disconnect(quit)}
          onPing={() => handlePing(activePeer)}
          onRequestTrust={() => handleRequestTrust(activePeer, defaultProfileId)}
          onStartPin={() => handleStartPin(activePeer, defaultProfileId)}
          onWake={() => openWol(activePeer)}
          onPower={(action) => handlePower(activePeer, action)}
          onAddQuick={() => setQuickOpen(true)}
        />
      ) : (
        <AllDevicesGrid
          peers={peers}
          selfNode={selfNode ?? null}
          version={tailscale?.version}
          pingMap={pingMap}
          onSelect={(ip) => {
            selectDevice(ip);
            setDevicesViewMode("detail");
          }}
          onConnect={handleConnect}
          onAddManual={() => setAddOpen(true)}
          onRemoveManual={handleRemoveManual}
        />
      )}

      <TrustSheet
        state={trustDialog}
        onClose={() => setTrustDialog(null)}
        onCheck={handleCheckTrust}
      />
      <PairSheet
        state={pairWizard}
        onClose={closePairWizard}
        onRequestTrust={handleRequestTrust}
        onStartPin={handleStartPin}
      />
      <WolSheet draft={wolDraft} onClose={() => setWolDraft(null)} onSubmit={handleSendWol} />
      <AddDeviceSheet
        open={addOpen}
        onClose={() => setAddOpen(false)}
        onSubmit={handleAddManual}
      />
      <QuickLaunchSheet
        open={quickOpen}
        onClose={() => setQuickOpen(false)}
        onSubmit={handleAddQuick}
      />
    </>
  );
}
