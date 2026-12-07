import { useEffect, useMemo, useRef, useState } from "react";
import { useNavigate } from "react-router-dom";
import {
  Activity,
  Briefcase,
  FolderSync,
  Gamepad2,
  KeyRound,
  LayoutGrid,
  Lock,
  Monitor,
  Moon,
  MoreVertical,
  Play,
  Plus,
  Power,
  RefreshCw,
  RotateCw,
  Search,
  ShieldCheck,
  SlidersHorizontal,
  Square,
  Tv,
  Wifi,
  X,
} from "lucide-react";
import {
  api,
  isTauriRuntime,
  type ManualPairStatusEvent,
  type Profile,
  type SunshineApp,
  type TsPeer,
} from "@/api/tauri";
import { LatencyBadge } from "@/components/LatencyBadge";
import { useAppStore } from "@/stores/appStore";

function WindowsHeroWatermark() {
  return (
    <svg
      viewBox="0 0 220 220"
      className="pointer-events-none absolute right-[8%] top-1/2 h-[185px] w-[185px] -translate-y-1/2 select-none opacity-[0.22]"
      aria-hidden="true"
    >
      <defs>
        <linearGradient id="rl-win-pane" x1="0" y1="0" x2="1" y2="1">
          <stop offset="0%" stopColor="#FFFFFF" stopOpacity="0.95" />
          <stop offset="100%" stopColor="#BFDBFE" stopOpacity="0.45" />
        </linearGradient>
      </defs>
      <polygon points="16,38 102,24 102,106 16,106" fill="url(#rl-win-pane)" />
      <polygon points="110,23 206,8 206,106 110,106" fill="url(#rl-win-pane)" />
      <polygon points="16,114 102,114 102,196 16,182" fill="url(#rl-win-pane)" />
      <polygon points="110,114 206,114 206,212 110,197" fill="url(#rl-win-pane)" />
    </svg>
  );
}

export function Devices() {
  const navigate = useNavigate();
  const {
    tailscale,
    config,
    session,
    loadingDevices,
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
  const [searchQuery, setSearchQuery] = useState("");
  const [menuOpen, setMenuOpen] = useState(false);
  const menuRef = useRef<HTMLDivElement | null>(null);

  const [remoteApps, setRemoteApps] = useState<SunshineApp[]>([]);
  const [loadingApps, setLoadingApps] = useState(false);

  const [trustDialog, setTrustDialog] = useState<{
    hostIp: string;
    hostName: string;
    code: string;
    pendingProfileId?: string;
  } | null>(null);
  const [pairWizard, setPairWizard] = useState<{
    peer: TsPeer;
    profileId: string;
    reason: string;
    kind: "trust_or_pair" | "host_unready" | "manual_only";
    manualPin: string | null;
    manualState: "idle" | "waiting" | "paired" | "failed";
    manualMessage: string;
  } | null>(null);
  const [wolModal, setWolModal] = useState<{
    name: string;
    ts_ip: string;
    mac: string;
    wol_relay: string;
  } | null>(null);
  const [quickAddModal, setQuickAddModal] = useState(false);
  const [manualModal, setManualModal] = useState(false);
  const [manualDraft, setManualDraft] = useState({ name: "", ip: "", mac: "" });
  const [quickDraft, setQuickDraft] = useState({
    name: "",
    host_app: "RL·Desktop",
    resolution: "1920x1080",
    fps: 60,
    bitrateMbps: 25,
  });

  const peers = tailscale?.peers ?? [];
  const selfNode = tailscale?.self_node;
  const profiles = config?.profile ?? [];
  const defaultProfileId = config?.client.default_profile ?? "office";
  const defaultProfile =
    profiles.find((p) => p.id === defaultProfileId) ?? profiles[0];

  const activePeer: TsPeer | null = useMemo(() => {
    if (peers.length === 0) return null;
    if (selectedDeviceIp) {
      const found = peers.find((p) => p.ip4 === selectedDeviceIp);
      if (found) return found;
    }
    return peers.find((p) => p.online) ?? peers[0];
  }, [peers, selectedDeviceIp]);

  // Close overflow menu on outside click or device switch
  useEffect(() => {
    setMenuOpen(false);
  }, [activePeer?.ip4, devicesViewMode]);

  useEffect(() => {
    if (!menuOpen) return;
    const onDown = (e: MouseEvent) => {
      if (menuRef.current && !menuRef.current.contains(e.target as Node)) {
        setMenuOpen(false);
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        setMenuOpen(false);
      }
    };
    window.addEventListener("mousedown", onDown);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("mousedown", onDown);
      window.removeEventListener("keydown", onKey);
    };
  }, [menuOpen]);

  // Load remote Sunshine apps when viewing an online trusted peer in Tauri runtime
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

  // 等待互信弹窗打开时每 2 秒自动检查一次批准状态，宿主机点批准后自动关闭并继续连接
  useEffect(() => {
    if (!trustDialog || !isTauriRuntime()) return;
    let cancelled = false;
    const timer = window.setInterval(async () => {
      try {
        const ok = await api.checkRemoteTrust(trustDialog.hostIp);
        if (ok && !cancelled) {
          const targetIp = trustDialog.hostIp;
          const targetName = trustDialog.hostName;
          const retryProfile = trustDialog.pendingProfileId;
          setTrustDialog(null);
          pushToast("success", "互信已生效，正在刷新设备状态...");
          await refreshDevices();
          if (retryProfile) {
            const okConn = await connect({
              hostIp: targetIp,
              hostName: targetName,
              profileId: retryProfile,
              autoPair: true,
            });
            if (!okConn) {
              const err = useAppStore.getState().lastConnectError ?? "";
              if (err.includes("NEED_PAIR_HOST_UNREADY:") || err.includes("NEED_MANUAL_PAIR:")) {
                const peerMatch = (useAppStore.getState().tailscale?.peers ?? []).find(
                  (p) => p.ip4 === targetIp
                );
                if (peerMatch) {
                  setPairWizard({
                    peer: peerMatch,
                    profileId: retryProfile,
                    reason: err
                      .replace(/^(?:.*?)(NEED_PAIR_HOST_UNREADY|NEED_MANUAL_PAIR):/, "")
                      .trim(),
                    kind: err.includes("NEED_PAIR_HOST_UNREADY:")
                      ? "host_unready"
                      : "manual_only",
                    manualPin: null,
                    manualState: "idle",
                    manualMessage: "",
                  });
                }
              }
            }
          }
        }
      } catch {
        // ignore transient errors while polling
      }
    }, 2000);
    return () => {
      cancelled = true;
      window.clearInterval(timer);
    };
  }, [trustDialog?.hostIp, trustDialog?.pendingProfileId]);

  // 监听后端手动 4 位 PIN 配对实时事件，配对完成瞬间自动关闭弹窗并拉起串流
  useEffect(() => {
    if (!isTauriRuntime()) return;
    const unlistenP = api.onEvent<ManualPairStatusEvent>("pair://status", (ev) => {
      setPairWizard((prev) => {
        if (!prev || prev.peer.ip4 !== ev.host_ip) return prev;
        if (ev.state === "paired") {
          const targetPeer = prev.peer;
          const targetProfile = prev.profileId;
          pushToast("success", `${targetPeer.hostname} 配对成功，正在自动连接...`);
          window.setTimeout(() => {
            connect({
              hostIp: targetPeer.ip4,
              hostName: targetPeer.hostname,
              profileId: targetProfile,
              autoPair: true,
            });
          }, 300);
          return null;
        }
        return {
          ...prev,
          manualPin: ev.pin || prev.manualPin,
          manualState:
            ev.state === "waiting"
              ? "waiting"
              : ev.state === "failed"
              ? "failed"
              : "idle",
          manualMessage: ev.message,
        };
      });
    });
    return () => {
      unlistenP.then((fn) => fn()).catch(() => {});
    };
  }, []);

  const openPairWizardFromError = (
    peer: TsPeer,
    profileId: string,
    rawErr: string
  ) => {
    const cleanReason = rawErr
      .replace(/^(?:.*?)(NEED_TRUST_OR_PAIR|NEED_PAIR_HOST_UNREADY|NEED_MANUAL_PAIR):/, "")
      .trim();
    const kind = rawErr.includes("NEED_TRUST_OR_PAIR:")
      ? "trust_or_pair"
      : rawErr.includes("NEED_PAIR_HOST_UNREADY:")
      ? "host_unready"
      : "manual_only";
    setPairWizard({
      peer,
      profileId,
      reason: cleanReason,
      kind,
      manualPin: null,
      manualState: "idle",
      manualMessage: "",
    });
  };

  const handleQuickConnect = async (peer: TsPeer, profileId: string) => {
    if (!peer.online) {
      pushToast("warn", `${peer.hostname} 当前离线，可先发送 WOL 唤醒`);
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

  const handleStartManualPinPair = async (peer: TsPeer, profileId: string) => {
    try {
      if (!isTauriRuntime()) {
        setPairWizard({
          peer,
          profileId,
          reason: "请使用下方 4 位 PIN 在被控端 Sunshine 网页后台完成一次性配对",
          kind: "manual_only",
          manualPin: "4829",
          manualState: "waiting",
          manualMessage: "请在被控端打开 https://localhost:47990/pin 输入 4829",
        });
        return;
      }
      const info = await api.startManualPair(peer.ip4);
      if (!info.pin) {
        // 已配对，后端已推送 paired 事件
        setPairWizard(null);
        return;
      }
      setPairWizard((prev) => ({
        peer,
        profileId,
        reason: prev?.reason ?? "完成一次性 Moonlight 配对后即可直接串流",
        kind: prev?.kind ?? "manual_only",
        manualPin: info.pin,
        manualState: "waiting",
        manualMessage: `请在被控端打开 Sunshine 网页后台（https://localhost:47990/pin）输入 4 位 PIN 码：${info.pin}`,
      }));
    } catch (err) {
      pushToast("error", `启动手动配对失败: ${String(err)}`);
    }
  };

  const handleClosePairWizard = () => {
    if (isTauriRuntime()) {
      api.cancelManualPair().catch(() => {});
    }
    setPairWizard(null);
  };

  const handleLaunchRemoteApp = async (peer: TsPeer, appName: string) => {
    if (!peer.online) return;
    const base = defaultProfile;
    const existing = profiles.find(
      (p) => p.host_app.toLowerCase() === appName.toLowerCase()
    );
    if (existing) {
      await handleQuickConnect(peer, existing.id);
      return;
    }
    const profileId = base?.id ?? "office";
    const ok = await connect({
      hostIp: peer.ip4,
      hostName: peer.hostname,
      profileId,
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
        openPairWizardFromError(peer, profileId, err);
      }
    }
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
      pushToast(
        "error",
        `发起互信失败（确认对端已运行 RhineLink Host）: ${String(err)}`
      );
    }
  };

  const handleCheckTrust = async () => {
    if (!trustDialog) return;
    try {
      const ok = await api.checkRemoteTrust(trustDialog.hostIp);
      if (ok) {
        pushToast("success", "互信已生效，现在支持免 PIN 配对与办公增强");
        setTrustDialog(null);
        refreshDevices();
      } else {
        pushToast("info", "对方尚未点击批准，请稍后再检查");
      }
    } catch (err) {
      pushToast("error", `检查互信状态失败: ${String(err)}`);
    }
  };

  const handleRemotePower = async (
    peer: TsPeer,
    action: "lock" | "sleep" | "restart" | "shutdown"
  ) => {
    setMenuOpen(false);
    const labelMap = {
      lock: "锁屏",
      sleep: "睡眠",
      restart: "重启",
      shutdown: "关机",
    };
    if (action === "restart" || action === "shutdown") {
      if (
        !window.confirm(
          `确定要对远程主机 ${peer.hostname} 执行「${labelMap[action]}」吗？`
        )
      ) {
        return;
      }
    }
    try {
      await api.remotePower(peer.ip4, action);
      pushToast("success", `已向 ${peer.hostname} 发送${labelMap[action]}指令`);
    } catch (err) {
      pushToast("error", String(err));
    }
  };

  const openWolDialog = (peer: TsPeer) => {
    setMenuOpen(false);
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
        const existing = config.devices.find(
          (d) => d.ts_ip === wolModal.ts_ip
        );
        const nextDevices = [
          {
            ...(existing ?? {
              name: wolModal.name,
              ts_ip: wolModal.ts_ip,
              last_profile: "office",
              last_connected_at: null,
            }),
            name: wolModal.name,
            ts_ip: wolModal.ts_ip,
            mac: wolModal.mac.trim(),
            wol_relay: wolModal.wol_relay.trim(),
            manual: existing?.manual ?? false,
          },
          ...config.devices.filter((d) => d.ts_ip !== wolModal.ts_ip),
        ];
        await saveConfig({ ...config, devices: nextDevices });
      }
      await api.wakeHost(
        wolModal.mac.trim(),
        wolModal.wol_relay.trim() || undefined
      );
      pushToast("success", `已发送 WOL 魔术包至 ${wolModal.mac.trim()}`);
      setWolModal(null);
    } catch (err) {
      pushToast("error", String(err));
    }
  };

  const handleAddManualDevice = async () => {
    const name = manualDraft.name.trim();
    const ip = manualDraft.ip.trim();
    if (!name || !ip) {
      pushToast("warn", "请填写设备名称与私网/局域网 IP");
      return;
    }
    try {
      if (isTauriRuntime()) {
        const saved = await api.addManualDevice(
          name,
          ip,
          manualDraft.mac.trim() || undefined
        );
        applyConfig(saved);
        await refreshDevices();
      }
      pushToast("success", `已添加直连设备 ${name} (${ip})`);
      setManualModal(false);
      setManualDraft({ name: "", ip: "", mac: "" });
    } catch (err) {
      pushToast("error", `添加设备失败: ${String(err)}`);
    }
  };

  const handleRemoveManualDevice = async (ip: string, name: string) => {
    try {
      if (isTauriRuntime()) {
        const saved = await api.removeManualDevice(ip);
        applyConfig(saved);
        await refreshDevices();
      }
      pushToast("info", `已移除手动设备 ${name}`);
    } catch (err) {
      pushToast("error", String(err));
    }
  };

  const handleAddQuickLaunch = async () => {
    const name = quickDraft.name.trim();
    const hostApp = quickDraft.host_app.trim();
    if (!name || !hostApp) {
      pushToast("warn", "请填写启动项名称和被控端 Sunshine 应用名");
      return;
    }
    const nextProfile: Profile = {
      id: `quick-${Date.now().toString(36)}`,
      name,
      description: `快速启动 ${hostApp}`,
      builtin: false,
      resolution: quickDraft.resolution,
      fps: quickDraft.fps,
      bitrate_kbps: quickDraft.bitrateMbps * 1000,
      codec: "HEVC",
      yuv444: false,
      vsync: true,
      frame_pacing: true,
      absolute_mouse: false,
      display_mode: "borderless",
      capture_system_keys: "fullscreen",
      audio_config: "stereo",
      multi_controller: true,
      background_gamepad: false,
      performance_overlay: false,
      quit_after: false,
      keep_awake: true,
      host_app: hostApp,
      host_actions: ["keep_awake"],
    };
    const ok = await saveProfile(nextProfile);
    if (ok) {
      setQuickAddModal(false);
      setQuickDraft({
        name: "",
        host_app: "RL·Desktop",
        resolution: "1920x1080",
        fps: 60,
        bitrateMbps: 25,
      });
    }
  };

  const extraRemoteApps = useMemo(() => {
    const covered = new Set(profiles.map((p) => p.host_app.toLowerCase()));
    return remoteApps.filter((a) => !covered.has(a.name.toLowerCase()));
  }, [profiles, remoteApps]);

  const filteredPeers = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    if (!q) return peers;
    return peers.filter(
      (p) =>
        p.hostname.toLowerCase().includes(q) ||
        p.ip4.includes(q) ||
        p.os.toLowerCase().includes(q)
    );
  }, [peers, searchQuery]);

  // Empty state when tailnet has no peers
  if (peers.length === 0) {
    return (
      <div className="mx-auto max-w-3xl py-10">
        {selfNode && (
          <div className="mb-6 flex flex-wrap items-center justify-between gap-4 rounded-2xl border border-chrome-200 bg-chrome-50 px-5 py-4">
            <div className="flex items-center gap-3">
              <div className="flex h-10 w-10 items-center justify-center rounded-xl bg-brand-50 text-brand-600">
                <Monitor className="h-5 w-5" strokeWidth={1.75} />
              </div>
              <div>
                <div className="flex items-center gap-2">
                  <span className="text-sm font-semibold text-ink-900">
                    {selfNode.hostname}
                  </span>
                  <span className="rounded-full bg-brand-50 px-2 py-0.5 text-[10px] font-medium text-brand-700">
                    本机
                  </span>
                </div>
                <div className="mt-0.5 font-mono text-xs text-ink-500">
                  {selfNode.ip4} · {selfNode.dns_name}
                </div>
              </div>
            </div>
            <button
              type="button"
              onClick={() => refreshDevices()}
              disabled={loadingDevices}
              className="inline-flex items-center gap-1.5 rounded-xl border border-chrome-300 bg-white px-3.5 py-2 text-xs font-medium text-ink-700 transition hover:border-brand-500 hover:text-brand-600 disabled:opacity-50"
            >
              <RefreshCw
                className={`h-3.5 w-3.5 ${loadingDevices ? "animate-spin" : ""}`}
                strokeWidth={1.75}
              />
              刷新设备
            </button>
          </div>
        )}

        <div className="rounded-2xl border border-dashed border-chrome-300 bg-chrome-50/70 px-8 py-14 text-center">
          <div className="mx-auto flex h-12 w-12 items-center justify-center rounded-2xl bg-brand-50 text-brand-600">
            <Wifi className="h-6 w-6" strokeWidth={1.75} />
          </div>
          <h2 className="mt-4 text-base font-semibold text-ink-900">
            {config?.network_mode === "easytier"
              ? "尚未加入 EasyTier 组网或暂无在线对端"
              : config?.network_mode === "direct"
              ? "尚未添加局域网直连设备"
              : "当前组网中暂无其他在线设备"}
          </h2>
          <p className="mx-auto mt-2 max-w-md text-xs leading-relaxed text-ink-500">
            {config?.network_mode === "easytier"
              ? "无需安装 Tailscale，点击下方「配置免装组网」生成或粘贴房间口令，两台电脑即可跨公网加密直连；同局域网也可直接手动添加设备 IP。"
              : "点击下方按钮手动添加同局域网或已有私网中的被控端 IP，即可一键串流与传文件。"}
          </p>
          <div className="mt-5 flex flex-wrap items-center justify-center gap-2.5">
            {config?.network_mode === "easytier" && (
              <button
                type="button"
                onClick={() => navigate("/network")}
                className="inline-flex items-center gap-1.5 rounded-xl bg-brand-600 px-4 py-2 text-xs font-semibold text-white transition hover:bg-brand-700"
              >
                配置 EasyTier 免装组网
              </button>
            )}
            <button
              type="button"
              onClick={() => setManualModal(true)}
              className="inline-flex items-center gap-1.5 rounded-xl border border-chrome-300 bg-white px-4 py-2 text-xs font-medium text-ink-700 transition hover:border-brand-500 hover:text-brand-600"
            >
              <Plus className="h-3.5 w-3.5" strokeWidth={1.75} />
              手动添加局域网/直连设备
            </button>
          </div>
        </div>

        {manualModal && (
          <div className="fixed inset-0 z-50 flex items-center justify-center bg-ink-900/35 p-4 backdrop-blur-[2px]">
            <div className="w-full max-w-md rounded-2xl border border-chrome-200 bg-white p-6 shadow-popover">
              <div className="flex items-start justify-between">
                <div>
                  <h3 className="text-base font-semibold text-ink-900">
                    手动添加直连设备
                  </h3>
                  <p className="mt-1 text-xs text-ink-500">
                    支持局域网私网 IP（192.168.x.x / 10.x.x.x / 172.16.x.x）或虚拟组网 IP
                  </p>
                </div>
                <button
                  type="button"
                  onClick={() => setManualModal(false)}
                  className="rounded-lg p-1 text-ink-400 hover:bg-chrome-100 hover:text-ink-700"
                >
                  <X className="h-4 w-4" />
                </button>
              </div>
              <div className="mt-4 space-y-3 text-xs">
                <div>
                  <label className="mb-1 block font-medium text-ink-700">设备名称</label>
                  <input
                    value={manualDraft.name}
                    onChange={(e) => setManualDraft({ ...manualDraft, name: e.target.value })}
                    placeholder="例如：家里游戏主机"
                    className="w-full rounded-xl border border-chrome-300 bg-chrome-50 px-3 py-2 text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
                  />
                </div>
                <div>
                  <label className="mb-1 block font-medium text-ink-700">私网 / 局域网 IP</label>
                  <input
                    value={manualDraft.ip}
                    onChange={(e) => setManualDraft({ ...manualDraft, ip: e.target.value })}
                    placeholder="例如：192.168.1.50 或 10.126.126.25"
                    className="w-full rounded-xl border border-chrome-300 bg-chrome-50 px-3 py-2 font-mono text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
                  />
                </div>
                <div>
                  <label className="mb-1 block font-medium text-ink-700">MAC 地址（可选，用于 WOL 唤醒）</label>
                  <input
                    value={manualDraft.mac}
                    onChange={(e) => setManualDraft({ ...manualDraft, mac: e.target.value })}
                    placeholder="AA:BB:CC:DD:EE:FF"
                    className="w-full rounded-xl border border-chrome-300 bg-chrome-50 px-3 py-2 font-mono text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
                  />
                </div>
              </div>
              <div className="mt-5 flex justify-end gap-2">
                <button
                  type="button"
                  onClick={() => setManualModal(false)}
                  className="rounded-xl border border-chrome-300 bg-white px-4 py-2 text-xs font-medium text-ink-700 hover:bg-chrome-100"
                >
                  取消
                </button>
                <button
                  type="button"
                  onClick={handleAddManualDevice}
                  className="rounded-xl bg-brand-600 px-4 py-2 text-xs font-semibold text-white hover:bg-brand-700"
                >
                  保存设备
                </button>
              </div>
            </div>
          </div>
        )}
      </div>
    );
  }

  return (
    <div className="mx-auto max-w-[880px]">
      {devicesViewMode === "detail" && activePeer ? (
        (() => {
          const peer = activePeer;
          const latency = pingMap[peer.ip4] ?? peer.latency_ms;
          const agent = peer.rhinelink;
          const isStreamingHere =
            session.state !== "idle" && session.host_ip === peer.ip4;
          const isRelay = peer.online && peer.link.kind === "relay";

          return (
            <div className="space-y-6">
              {/* Row 1: Device Status Pill + Bold Hostname + Overflow Menu */}
              <div className="flex flex-wrap items-center justify-between gap-3">
                <div className="flex items-center gap-3">
                  <LatencyBadge
                    online={peer.online}
                    link={peer.link}
                    latencyMs={latency}
                    size="md"
                  />
                  <h1 className="text-[22px] font-bold tracking-tight text-ink-900">
                    {peer.hostname}
                  </h1>

                  {/* Overflow ⋮ menu */}
                  <div className="relative" ref={menuRef}>
                    <button
                      type="button"
                      onClick={() => setMenuOpen((v) => !v)}
                      aria-label="更多设备操作"
                      className="flex h-8 w-8 items-center justify-center rounded-lg text-ink-500 transition hover:bg-chrome-100 hover:text-ink-900"
                    >
                      <MoreVertical className="h-4 w-4" strokeWidth={1.75} />
                    </button>

                    {menuOpen && (
                      <div
                        role="menu"
                        aria-label="设备更多操作"
                        className="absolute left-0 top-10 z-30 w-52 rounded-xl border border-chrome-200 bg-white p-1.5 text-xs shadow-popover"
                      >
                        <button
                          type="button"
                          onClick={() => {
                            setMenuOpen(false);
                            handlePing(peer);
                          }}
                          className="flex w-full items-center gap-2.5 rounded-lg px-3 py-2 text-left text-ink-700 transition hover:bg-chrome-100 hover:text-ink-900"
                        >
                          <Activity className="h-3.5 w-3.5 text-brand-600" />
                          链路测速 (Ping)
                        </button>
                        {agent && !agent.trusted && (
                          <button
                            type="button"
                            onClick={() => {
                              setMenuOpen(false);
                              handleRequestTrust(peer);
                            }}
                            className="flex w-full items-center gap-2.5 rounded-lg px-3 py-2 text-left text-brand-600 transition hover:bg-brand-50"
                          >
                            <KeyRound className="h-3.5 w-3.5" />
                            建立 Ed25519 互信
                          </button>
                        )}
                        <button
                          type="button"
                          onClick={() => {
                            setMenuOpen(false);
                            navigate(`/connect/${encodeURIComponent(peer.ip4)}`, {
                              state: { peer },
                            });
                          }}
                          className="flex w-full items-center gap-2.5 rounded-lg px-3 py-2 text-left text-ink-700 transition hover:bg-chrome-100 hover:text-ink-900"
                        >
                          <SlidersHorizontal className="h-3.5 w-3.5 text-ink-500" />
                          高级连接参数
                        </button>
                        <button
                          type="button"
                          onClick={() => openWolDialog(peer)}
                          className="flex w-full items-center gap-2.5 rounded-lg px-3 py-2 text-left text-ink-700 transition hover:bg-chrome-100 hover:text-ink-900"
                        >
                          <Power className="h-3.5 w-3.5 text-emerald-600" />
                          WOL 远程唤醒
                        </button>

                        {peer.online && agent?.trusted && (
                          <>
                            <div className="my-1 border-t border-chrome-200" />
                            <button
                              type="button"
                              onClick={() => handleRemotePower(peer, "lock")}
                              className="flex w-full items-center gap-2.5 rounded-lg px-3 py-2 text-left text-ink-700 transition hover:bg-chrome-100 hover:text-ink-900"
                            >
                              <Lock className="h-3.5 w-3.5 text-ink-500" />
                              远程锁屏
                            </button>
                            <button
                              type="button"
                              onClick={() => handleRemotePower(peer, "sleep")}
                              className="flex w-full items-center gap-2.5 rounded-lg px-3 py-2 text-left text-ink-700 transition hover:bg-chrome-100 hover:text-ink-900"
                            >
                              <Moon className="h-3.5 w-3.5 text-ink-500" />
                              远程睡眠
                            </button>
                            <button
                              type="button"
                              onClick={() => handleRemotePower(peer, "restart")}
                              className="flex w-full items-center gap-2.5 rounded-lg px-3 py-2 text-left text-amber-700 transition hover:bg-amber-50"
                            >
                              <RotateCw className="h-3.5 w-3.5" />
                              远程重启
                            </button>
                            <button
                              type="button"
                              onClick={() => handleRemotePower(peer, "shutdown")}
                              className="flex w-full items-center gap-2.5 rounded-lg px-3 py-2 text-left text-rose-600 transition hover:bg-rose-50"
                            >
                              <Power className="h-3.5 w-3.5" />
                              远程关机
                            </button>
                          </>
                        )}
                      </div>
                    )}
                  </div>
                </div>

                {/* Right quiet metadata & trust chip */}
                <div className="flex items-center gap-2 text-xs">
                  <span className="rounded-lg bg-chrome-100 px-2.5 py-1 font-mono text-[11px] text-ink-500">
                    {peer.ip4}
                  </span>
                  {agent &&
                    (agent.trusted ? (
                      <span className="inline-flex items-center gap-1 rounded-lg bg-emerald-50 px-2.5 py-1 text-[11px] font-medium text-emerald-700">
                        <ShieldCheck className="h-3.5 w-3.5" strokeWidth={1.75} />
                        已互信
                      </span>
                    ) : (
                      <button
                        type="button"
                        onClick={() => handleRequestTrust(peer)}
                        className="inline-flex items-center gap-1 rounded-lg border border-brand-200 bg-brand-50 px-2.5 py-1 text-[11px] font-medium text-brand-700 transition hover:bg-brand-100"
                      >
                        <KeyRound className="h-3 w-3" strokeWidth={1.75} />
                        建立互信
                      </button>
                    ))}
                </div>
              </div>

              {/* Row 2: Signature Hero Preview Card + Integrated 5-Slot Bottom Action Dock */}
              <div className="overflow-hidden rounded-2xl border border-chrome-200 bg-white shadow-card">
                {/* Atmospheric blue Windows-style hero surface */}
                <div
                  className={`relative flex h-[252px] flex-col justify-between overflow-hidden px-7 py-6 ${
                    peer.online
                      ? "bg-[linear-gradient(128deg,#42C0FF_0%,#2E8AF7_48%,#4F6EE8_100%)]"
                      : "bg-[linear-gradient(128deg,#6CB4E8_0%,#588BD9_50%,#6073C4_100%)]"
                  }`}
                >
                  {/* Subtle ambient diagonal highlight + bottom-left contrast scrim */}
                  <div
                    className="pointer-events-none absolute -left-24 -top-24 h-72 w-72 rounded-full bg-white/15 blur-3xl"
                    aria-hidden="true"
                  />
                  <div
                    className="pointer-events-none absolute inset-x-0 bottom-0 h-28 bg-gradient-to-t from-brand-700/35 to-transparent"
                    aria-hidden="true"
                  />
                  <WindowsHeroWatermark />

                  {/* Top hardware / OS pill */}
                  <div className="relative z-10 flex flex-wrap items-center justify-between gap-2">
                    <div className="inline-flex items-center gap-2 rounded-full bg-ink-900/20 px-3 py-1 text-[11px] font-medium text-white backdrop-blur-sm">
                      <span className="uppercase">{peer.os}</span>
                      <span className="opacity-60">·</span>
                      <span className="font-mono">{peer.ip4}</span>
                      {agent?.gpu_name && (
                        <>
                          <span className="opacity-60">·</span>
                          <span className="max-w-[240px] truncate">
                            {agent.gpu_name}
                          </span>
                        </>
                      )}
                    </div>

                    {isRelay && (
                      <button
                        type="button"
                        onClick={() => navigate("/diagnostics")}
                        className="rounded-full bg-amber-400/90 px-3 py-1 text-[11px] font-semibold text-ink-900 shadow-sm transition hover:bg-amber-300"
                      >
                        当前经中继连接，点此诊断直连
                      </button>
                    )}
                  </div>

                  {/* Primary Action CTA inside Hero */}
                  <div className="relative z-10 flex flex-col items-start gap-2.5">
                    {isStreamingHere ? (
                      <div className="flex flex-wrap items-center gap-2.5">
                        <button
                          type="button"
                          onClick={() => disconnect(false)}
                          className="inline-flex items-center gap-2 rounded-xl bg-white px-5 py-2.5 text-sm font-semibold text-rose-600 shadow-hero transition hover:bg-rose-50"
                        >
                          <Square className="h-4 w-4" strokeWidth={2} />
                          断开当前串流
                        </button>
                        <button
                          type="button"
                          onClick={() => disconnect(true)}
                          className="inline-flex items-center gap-1.5 rounded-xl border border-white/35 bg-white/15 px-4 py-2.5 text-xs font-medium text-white backdrop-blur-sm transition hover:bg-white/25"
                        >
                          结束远程应用
                        </button>
                      </div>
                    ) : peer.online ? (
                      <>
                        <div className="flex flex-wrap items-center gap-2.5">
                          <button
                            type="button"
                            onClick={() =>
                              handleQuickConnect(peer, defaultProfileId)
                            }
                            className="inline-flex items-center gap-2 rounded-xl bg-white px-6 py-2.5 text-sm font-semibold text-brand-600 shadow-hero transition hover:bg-brand-50 active:scale-[0.99]"
                          >
                            <Play
                              className="h-4 w-4 fill-brand-600"
                              strokeWidth={1.75}
                            />
                            开始远程控制
                          </button>
                          {agent && !agent.trusted && (
                            <button
                              type="button"
                              onClick={() =>
                                handleRequestTrust(peer, defaultProfileId)
                              }
                              className="inline-flex items-center gap-1.5 rounded-xl border border-white/40 bg-white/15 px-4 py-2.5 text-xs font-semibold text-white backdrop-blur-sm transition hover:bg-white/25"
                            >
                              <KeyRound className="h-3.5 w-3.5" strokeWidth={1.75} />
                              互信配对（免 PIN）
                            </button>
                          )}
                          <button
                            type="button"
                            onClick={() =>
                              handleStartManualPinPair(peer, defaultProfileId)
                            }
                            className="inline-flex items-center gap-1.5 rounded-xl border border-white/30 bg-ink-900/15 px-3.5 py-2.5 text-xs font-medium text-white/95 backdrop-blur-sm transition hover:bg-ink-900/25"
                          >
                            <ShieldCheck className="h-3.5 w-3.5" strokeWidth={1.75} />
                            PIN 配对
                          </button>
                        </div>
                        {defaultProfile && (
                          <span className="rounded-lg bg-ink-900/20 px-2.5 py-1 text-xs font-medium text-white backdrop-blur-sm">
                            默认预设：{defaultProfile.name} ·{" "}
                            {defaultProfile.resolution === "native"
                              ? "原生分辨率"
                              : defaultProfile.resolution}{" "}
                            {defaultProfile.fps}fps ·{" "}
                            {Math.round(defaultProfile.bitrate_kbps / 1000)}Mbps
                          </span>
                        )}
                      </>
                    ) : (
                      <>
                        <button
                          type="button"
                          onClick={() => openWolDialog(peer)}
                          className="inline-flex items-center gap-2 rounded-xl bg-white/95 px-5 py-2.5 text-sm font-semibold text-ink-900 shadow-card transition hover:bg-white"
                        >
                          <Power className="h-4 w-4 text-brand-600" strokeWidth={1.75} />
                          发送 WOL 远程唤醒
                        </button>
                        <span className="text-xs text-white/85">
                          设备当前离线，支持通过本机局域网或中继节点唤醒开机
                        </span>
                      </>
                    )}
                  </div>
                </div>

                {/* Integrated Seamless 5-Slot Action Dock (exact rhythm of reference) */}
                <div className="grid h-[54px] grid-cols-[1fr_1fr_1fr_1fr_56px] divide-x divide-chrome-200 border-t border-chrome-200 bg-white">
                  <button
                    type="button"
                    onClick={() =>
                      navigate("/transfer", { state: { targetPeer: peer } })
                    }
                    className="flex items-center justify-center gap-2 px-3 text-[13px] font-medium text-ink-700 transition hover:bg-chrome-50 hover:text-brand-600"
                  >
                    <FolderSync className="h-4 w-4 shrink-0" strokeWidth={1.75} />
                    <span className="truncate">文件传输</span>
                  </button>

                  <button
                    type="button"
                    disabled={!peer.online}
                    onClick={() => handleQuickConnect(peer, "office")}
                    className="flex items-center justify-center gap-2 px-3 text-[13px] font-medium text-ink-700 transition hover:bg-chrome-50 hover:text-brand-600 disabled:cursor-not-allowed disabled:text-ink-400"
                  >
                    <Briefcase className="h-4 w-4 shrink-0" strokeWidth={1.75} />
                    <span className="truncate">办公模式</span>
                  </button>

                  <button
                    type="button"
                    disabled={!peer.online}
                    onClick={() => handleQuickConnect(peer, "game")}
                    className="flex items-center justify-center gap-1.5 px-3 text-[13px] font-medium text-ink-700 transition hover:bg-chrome-50 hover:text-brand-600 disabled:cursor-not-allowed disabled:text-ink-400"
                  >
                    <Gamepad2 className="h-4 w-4 shrink-0" strokeWidth={1.75} />
                    <span className="truncate">游戏模式</span>
                    <span className="rounded bg-amber-100 px-1.5 py-0.5 text-[10px] font-semibold text-amber-700">
                      高刷
                    </span>
                  </button>

                  {peer.online ? (
                    <button
                      type="button"
                      onClick={() => handlePing(peer)}
                      className="flex items-center justify-center gap-2 px-3 text-[13px] font-medium text-ink-700 transition hover:bg-chrome-50 hover:text-brand-600"
                    >
                      <Activity className="h-4 w-4 shrink-0" strokeWidth={1.75} />
                      <span className="truncate">链路测速</span>
                    </button>
                  ) : (
                    <button
                      type="button"
                      onClick={() => openWolDialog(peer)}
                      className="flex items-center justify-center gap-2 px-3 text-[13px] font-medium text-ink-700 transition hover:bg-chrome-50 hover:text-brand-600"
                    >
                      <Power className="h-4 w-4 shrink-0" strokeWidth={1.75} />
                      <span className="truncate">WOL 唤醒</span>
                    </button>
                  )}

                  <button
                    type="button"
                    onClick={() =>
                      navigate(`/connect/${encodeURIComponent(peer.ip4)}`, {
                        state: { peer },
                      })
                    }
                    title="高级连接参数与显示器选择"
                    aria-label="高级连接参数"
                    className="flex items-center justify-center text-ink-700 transition hover:bg-chrome-50 hover:text-brand-600"
                  >
                    <LayoutGrid className="h-4 w-4" strokeWidth={1.75} />
                  </button>
                </div>
              </div>

              {/* Row 3: 「快速启动」 Dashed Section */}
              <div>
                <div className="mb-3 flex items-center justify-between">
                  <h2 className="text-[14px] font-medium text-ink-700">
                    快速启动
                  </h2>
                  <div className="flex items-center gap-3 text-xs text-ink-400">
                    {loadingApps && <span>正在拉取远端 Sunshine 应用...</span>}
                    <button
                      type="button"
                      onClick={() => navigate("/profiles")}
                      className="font-medium text-brand-600 hover:text-brand-700"
                    >
                      管理全部预设
                    </button>
                  </div>
                </div>

                <div className="rounded-2xl border border-dashed border-chrome-300 bg-chrome-50/60 p-4">
                  <div className="grid grid-cols-2 gap-3 sm:grid-cols-3 lg:grid-cols-4">
                    {profiles.map((p) => {
                      const isGame = p.id === "game";
                      const isOffice = p.id === "office";
                      const Icon = isGame
                        ? Gamepad2
                        : isOffice
                        ? Briefcase
                        : Tv;
                      return (
                        <button
                          key={p.id}
                          type="button"
                          disabled={!peer.online}
                          onClick={() => handleQuickConnect(peer, p.id)}
                          className="group flex flex-col justify-between rounded-xl border border-chrome-200 bg-white p-3.5 text-left transition hover:border-brand-500/60 hover:shadow-card disabled:cursor-not-allowed disabled:opacity-60"
                        >
                          <div className="flex items-center gap-2.5">
                            <span
                              className={`flex h-8 w-8 shrink-0 items-center justify-center rounded-lg ${
                                isGame
                                  ? "bg-amber-50 text-amber-600"
                                  : "bg-brand-50 text-brand-600"
                              }`}
                            >
                              <Icon className="h-4 w-4" strokeWidth={1.75} />
                            </span>
                            <div className="min-w-0">
                              <div className="truncate text-[13px] font-semibold text-ink-900 group-hover:text-brand-600">
                                {p.name}
                              </div>
                              <div className="truncate font-mono text-[10px] text-ink-400">
                                {p.host_app}
                              </div>
                            </div>
                          </div>
                          <div className="mt-3 font-mono text-[11px] text-ink-500">
                            {p.resolution === "native" ? "原生" : p.resolution} ·{" "}
                            {p.fps}fps · {Math.round(p.bitrate_kbps / 1000)}M
                          </div>
                        </button>
                      );
                    })}

                    {extraRemoteApps.map((app) => (
                      <button
                        key={app.name}
                        type="button"
                        disabled={!peer.online}
                        onClick={() => handleLaunchRemoteApp(peer, app.name)}
                        className="group flex flex-col justify-between rounded-xl border border-chrome-200 bg-white p-3.5 text-left transition hover:border-brand-500/60 hover:shadow-card disabled:cursor-not-allowed disabled:opacity-60"
                      >
                        <div className="flex items-center gap-2.5">
                          <span className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg bg-emerald-50 text-emerald-600">
                            <Tv className="h-4 w-4" strokeWidth={1.75} />
                          </span>
                          <div className="min-w-0">
                            <div className="truncate text-[13px] font-semibold text-ink-900 group-hover:text-brand-600">
                              {app.name}
                            </div>
                            <div className="text-[10px] text-emerald-700">
                              远端 Sunshine 应用
                            </div>
                          </div>
                        </div>
                        <div className="mt-3 text-[11px] text-ink-400">
                          点击一键启动串流
                        </div>
                      </button>
                    ))}

                    {/* Dashed "+ 添加" tile echoing reference */}
                    <button
                      type="button"
                      onClick={() => setQuickAddModal(true)}
                      className="flex min-h-[96px] flex-col items-center justify-center gap-1.5 rounded-xl border border-dashed border-chrome-300 bg-white/70 p-3.5 text-ink-500 transition hover:border-brand-500 hover:bg-brand-50/40 hover:text-brand-600"
                    >
                      <span className="flex h-8 w-8 items-center justify-center rounded-full bg-chrome-100 text-ink-500 transition group-hover:bg-brand-100">
                        <Plus className="h-4 w-4" strokeWidth={1.75} />
                      </span>
                      <span className="text-xs font-medium">添加</span>
                    </button>
                  </div>
                </div>
              </div>
            </div>
          );
        })()
      ) : (
        /* All Devices Mode (全部设备) */
        <div className="space-y-5">
          <div className="flex flex-wrap items-center justify-between gap-3">
            <div>
              <h1 className="text-[20px] font-bold tracking-tight text-ink-900">
                全部设备
              </h1>
              <p className="mt-0.5 text-xs text-ink-500">
                在线节点 {peers.filter((p) => p.online).length}/{peers.length} ·{" "}
                {config?.network_mode === "easytier"
                  ? "EasyTier 绿色加密私网"
                  : config?.network_mode === "direct"
                  ? "局域网直连模式"
                  : "Tailscale 100.x 私网互联"}
              </p>
            </div>

            <div className="flex flex-wrap items-center gap-2">
              <div className="relative">
                <Search
                  className="pointer-events-none absolute left-3 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-ink-400"
                  strokeWidth={1.75}
                />
                <input
                  value={searchQuery}
                  onChange={(e) => setSearchQuery(e.target.value)}
                  placeholder="搜索主机名或 IP..."
                  className="w-44 rounded-xl border border-chrome-200 bg-chrome-50 py-1.5 pl-8 pr-3 text-xs text-ink-900 placeholder:text-ink-400 focus:border-brand-500 focus:bg-white focus:outline-none"
                />
              </div>
              <button
                type="button"
                onClick={() => setManualModal(true)}
                className="inline-flex items-center gap-1 rounded-xl border border-brand-200 bg-brand-50 px-3 py-1.5 text-xs font-medium text-brand-700 transition hover:bg-brand-100"
              >
                <Plus className="h-3.5 w-3.5" strokeWidth={1.75} />
                添加设备
              </button>
              <button
                type="button"
                onClick={() => refreshDevices()}
                disabled={loadingDevices}
                className="inline-flex items-center gap-1.5 rounded-xl border border-chrome-300 bg-white px-3 py-1.5 text-xs font-medium text-ink-700 transition hover:border-brand-500 hover:text-brand-600 disabled:opacity-50"
              >
                <RefreshCw
                  className={`h-3.5 w-3.5 ${loadingDevices ? "animate-spin" : ""}`}
                  strokeWidth={1.75}
                />
                刷新
              </button>
            </div>
          </div>

          {selfNode && (
            <div className="flex flex-wrap items-center justify-between gap-3 rounded-2xl border border-chrome-200 bg-chrome-50 px-5 py-3.5">
              <div className="flex items-center gap-3">
                <div className="flex h-9 w-9 items-center justify-center rounded-xl bg-brand-50 text-brand-600">
                  <Monitor className="h-4 w-4" strokeWidth={1.75} />
                </div>
                <div>
                  <div className="flex items-center gap-2">
                    <span className="text-sm font-semibold text-ink-900">
                      {selfNode.hostname}
                    </span>
                    <span className="rounded-full bg-brand-50 px-2 py-0.5 text-[10px] font-medium text-brand-700">
                      本机
                    </span>
                  </div>
                  <div className="mt-0.5 font-mono text-xs text-ink-500">
                    {selfNode.ip4} · {selfNode.dns_name}
                  </div>
                </div>
              </div>
              <div className="text-xs text-ink-500">
                {tailscale?.version}
              </div>
            </div>
          )}

          <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
            {filteredPeers.map((peer) => {
              const latency = pingMap[peer.ip4] ?? peer.latency_ms;
              const agent = peer.rhinelink;
              return (
                <div
                  key={peer.id}
                  onClick={() => selectDevice(peer.ip4)}
                  role="button"
                  tabIndex={0}
                  onKeyDown={(e) => {
                    if (e.key === "Enter" || e.key === " ") {
                      e.preventDefault();
                      selectDevice(peer.ip4);
                    }
                  }}
                  className="flex cursor-pointer flex-col justify-between rounded-2xl border border-chrome-200 bg-white p-5 transition hover:border-brand-500/60 hover:shadow-card"
                >
                  <div>
                    <div className="flex items-start justify-between gap-2">
                      <div className="min-w-0">
                        <div className="flex flex-wrap items-center gap-2">
                          <h3 className="truncate text-base font-semibold text-ink-900">
                            {peer.hostname}
                          </h3>
                          <span className="rounded bg-chrome-100 px-1.5 py-0.5 font-mono text-[10px] uppercase text-ink-500">
                            {peer.os}
                          </span>
                          {agent?.trusted && (
                            <span className="rounded-full bg-emerald-50 px-2 py-0.5 text-[10px] font-medium text-emerald-700">
                              已互信
                            </span>
                          )}
                        </div>
                        <div className="mt-1 truncate font-mono text-xs text-ink-500">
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
                  </div>

                  <div
                    className="mt-4 flex items-center gap-2 border-t border-chrome-100 pt-3.5"
                    onClick={(e) => e.stopPropagation()}
                  >
                    <button
                      type="button"
                      disabled={!peer.online}
                      onClick={() => handleQuickConnect(peer, "office")}
                      className="flex-1 rounded-xl bg-brand-600 px-3 py-1.5 text-xs font-semibold text-white transition hover:bg-brand-700 disabled:bg-chrome-200 disabled:text-ink-400"
                    >
                      办公连接
                    </button>
                    <button
                      type="button"
                      disabled={!peer.online}
                      onClick={() => handleQuickConnect(peer, "game")}
                      className="flex-1 rounded-xl border border-chrome-300 bg-white px-3 py-1.5 text-xs font-medium text-ink-700 transition hover:border-brand-500 hover:text-brand-600 disabled:opacity-50"
                    >
                      游戏连接
                    </button>
                    <button
                      type="button"
                      onClick={() => {
                        selectDevice(peer.ip4);
                        setDevicesViewMode("detail");
                      }}
                      className="rounded-xl border border-chrome-200 bg-chrome-50 px-3 py-1.5 text-xs font-medium text-ink-700 transition hover:bg-chrome-100"
                    >
                      详情
                    </button>
                    {peer.id.startsWith("manual-") && (
                      <button
                        type="button"
                        onClick={() =>
                          handleRemoveManualDevice(peer.ip4, peer.hostname)
                        }
                        className="rounded-xl border border-rose-200 bg-rose-50 px-2.5 py-1.5 text-xs font-medium text-rose-600 transition hover:bg-rose-100"
                      >
                        移除
                      </button>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
        </div>
      )}

      {/* Client-side SAS Verification Modal */}
      {trustDialog && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-ink-900/35 p-4 backdrop-blur-[2px]">
          <div className="w-full max-w-sm rounded-2xl border border-chrome-200 bg-white p-6 text-center shadow-popover">
            <h3 className="text-base font-semibold text-ink-900">
              等待 {trustDialog.hostName} 确认互信
            </h3>
            <p className="mt-1 text-xs text-ink-500">
              请在被控端弹窗核对下方 6 位安全码并点击批准（批准后自动继续连接）
            </p>
            <div className="my-5 rounded-xl border border-brand-100 bg-brand-50/70 py-4 font-mono text-3xl font-bold tracking-[0.35em] text-brand-600">
              {trustDialog.code}
            </div>
            <div className="flex justify-center gap-2.5">
              <button
                type="button"
                onClick={handleCheckTrust}
                className="rounded-xl bg-brand-600 px-4 py-2 text-xs font-semibold text-white transition hover:bg-brand-700"
              >
                检查批准状态
              </button>
              <button
                type="button"
                onClick={() => setTrustDialog(null)}
                className="rounded-xl border border-chrome-300 bg-white px-4 py-2 text-xs font-medium text-ink-700 transition hover:bg-chrome-100"
              >
                关闭
              </button>
            </div>
          </div>
        </div>
      )}

      {/* One-Time Moonlight Pairing Guidance & Manual 4-Digit PIN Modal */}
      {pairWizard && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-ink-900/35 p-4 backdrop-blur-[2px]">
          <div className="w-full max-w-md rounded-2xl border border-chrome-200 bg-white p-6 shadow-popover">
            <div className="flex items-start justify-between gap-3">
              <div>
                <h3 className="text-base font-semibold text-ink-900">
                  首次连接需完成 Moonlight 配对 · {pairWizard.peer.hostname}
                </h3>
                <p className="mt-1 text-xs leading-relaxed text-ink-500">
                  {pairWizard.reason}
                </p>
              </div>
              <button
                type="button"
                onClick={handleClosePairWizard}
                aria-label="关闭配对窗口"
                className="rounded-lg p-1 text-ink-400 hover:bg-chrome-100 hover:text-ink-700"
              >
                <X className="h-4 w-4" />
              </button>
            </div>

            {pairWizard.manualPin ? (
              <div className="mt-4 rounded-2xl border border-brand-100 bg-brand-50/60 p-4 text-center">
                <div className="text-xs font-medium text-ink-700">
                  请在被控端浏览器打开{" "}
                  <code className="rounded bg-white px-1.5 py-0.5 font-mono text-brand-700">
                    https://localhost:47990/pin
                  </code>{" "}
                  并输入下方 4 位 PIN 码：
                </div>
                <div className="my-3.5 rounded-xl bg-white py-3.5 font-mono text-4xl font-bold tracking-[0.4em] text-brand-600 shadow-card">
                  {pairWizard.manualPin}
                </div>
                <div className="text-[11px] text-ink-500">
                  {pairWizard.manualState === "failed"
                    ? pairWizard.manualMessage
                    : "正在自动等待被控端确认 PIN，提交成功后将自动关闭窗口并开始串流..."}
                </div>
                <div className="mt-4 flex justify-center gap-2">
                  {pairWizard.manualState === "failed" && (
                    <button
                      type="button"
                      onClick={() =>
                        handleStartManualPinPair(
                          pairWizard.peer,
                          pairWizard.profileId
                        )
                      }
                      className="rounded-xl bg-brand-600 px-4 py-2 text-xs font-semibold text-white transition hover:bg-brand-700"
                    >
                      重新生成 PIN
                    </button>
                  )}
                  <button
                    type="button"
                    onClick={handleClosePairWizard}
                    className="rounded-xl border border-chrome-300 bg-white px-4 py-2 text-xs font-medium text-ink-700 transition hover:bg-chrome-100"
                  >
                    取消配对
                  </button>
                </div>
              </div>
            ) : (
              <div className="mt-4 space-y-3">
                {pairWizard.kind === "trust_or_pair" && (
                  <div className="rounded-xl border border-brand-100 bg-brand-50/50 p-3.5">
                    <div className="text-xs font-semibold text-ink-900">
                      方式一：双机互信（推荐，后续免输 PIN 且解锁剪贴板与传文件）
                    </div>
                    <p className="mt-1 text-[11px] leading-relaxed text-ink-500">
                      发起互信后在被控端弹窗点「批准」；若被控端已有 Sunshine，也可在被控端「被控端设置」绑定或初始化 Sunshine 凭据。
                    </p>
                    <button
                      type="button"
                      onClick={() =>
                        handleRequestTrust(pairWizard.peer, pairWizard.profileId)
                      }
                      className="mt-2.5 inline-flex items-center gap-1.5 rounded-xl bg-brand-600 px-3.5 py-2 text-xs font-semibold text-white transition hover:bg-brand-700"
                    >
                      <KeyRound className="h-3.5 w-3.5" strokeWidth={1.75} />
                      立即发起双机互信
                    </button>
                  </div>
                )}

                {pairWizard.kind === "host_unready" && (
                  <div className="rounded-xl border border-amber-200 bg-amber-50/70 p-3.5 text-[11px] leading-relaxed text-amber-900">
                    双机互信已建立，但被控端 RhineLink 尚未保存 Sunshine 网页后台凭据。你可以在被控端的「被控端设置」里绑定已有 Sunshine 账号（不覆盖原密码）或一键初始化，也可以直接使用下方方式完成一次性 PIN 配对。
                  </div>
                )}

                <div className="rounded-xl border border-chrome-200 bg-chrome-50/70 p-3.5">
                  <div className="text-xs font-semibold text-ink-900">
                    {pairWizard.kind === "trust_or_pair"
                      ? "方式二：手动 4 位 PIN 配对（免改被控端 Sunshine 密码）"
                      : "一键生成 4 位 PIN 配对（推荐，免改被控端 Sunshine 密码）"}
                  </div>
                  <p className="mt-1 text-[11px] leading-relaxed text-ink-500">
                    在被控端 Sunshine 网页（https://localhost:47990/pin）输入下方生成的 4 位数字，配对成功后自动开始串流，以后连接无需再次配对。
                  </p>
                  <button
                    type="button"
                    onClick={() =>
                      handleStartManualPinPair(
                        pairWizard.peer,
                        pairWizard.profileId
                      )
                    }
                    className="mt-2.5 inline-flex items-center gap-1.5 rounded-xl bg-ink-900 px-3.5 py-2 text-xs font-semibold text-white transition hover:bg-ink-700"
                  >
                    <ShieldCheck className="h-3.5 w-3.5" strokeWidth={1.75} />
                    生成 4 位 PIN 立即配对
                  </button>
                </div>
              </div>
            )}
          </div>
        </div>
      )}

      {/* WOL Modal */}
      {wolModal && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-ink-900/35 p-4 backdrop-blur-[2px]">
          <div className="w-full max-w-md rounded-2xl border border-chrome-200 bg-white p-6 shadow-popover">
            <div className="flex items-start justify-between">
              <div>
                <h3 className="text-base font-semibold text-ink-900">
                  远程唤醒 (WOL) · {wolModal.name}
                </h3>
                <p className="mt-1 text-xs text-ink-500">
                  魔术包无法跨三层路由直达；跨网段唤醒请填写被控端同局域网的唤醒中继 Tailscale IP。
                </p>
              </div>
              <button
                type="button"
                onClick={() => setWolModal(null)}
                className="rounded-lg p-1 text-ink-400 hover:bg-chrome-100 hover:text-ink-700"
              >
                <X className="h-4 w-4" />
              </button>
            </div>
            <div className="mt-4 space-y-3 text-xs">
              <div>
                <label className="mb-1 block font-medium text-ink-700">
                  目标主机 MAC 地址
                </label>
                <input
                  value={wolModal.mac}
                  onChange={(e) =>
                    setWolModal({ ...wolModal, mac: e.target.value })
                  }
                  placeholder="AA:BB:CC:DD:EE:FF"
                  className="w-full rounded-xl border border-chrome-300 bg-chrome-50 px-3 py-2 font-mono text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
                />
              </div>
              <div>
                <label className="mb-1 block font-medium text-ink-700">
                  局域网唤醒中继 Tailscale IP（留空则从本机局域网直发）
                </label>
                <input
                  value={wolModal.wol_relay}
                  onChange={(e) =>
                    setWolModal({ ...wolModal, wol_relay: e.target.value })
                  }
                  placeholder="例如 100.x.y.z（同局域网常开设备）"
                  className="w-full rounded-xl border border-chrome-300 bg-chrome-50 px-3 py-2 font-mono text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
                />
              </div>
            </div>
            <div className="mt-5 flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setWolModal(null)}
                className="rounded-xl border border-chrome-300 bg-white px-4 py-2 text-xs font-medium text-ink-700 hover:bg-chrome-100"
              >
                取消
              </button>
              <button
                type="button"
                onClick={handleSendWol}
                className="rounded-xl bg-brand-600 px-4 py-2 text-xs font-semibold text-white hover:bg-brand-700"
              >
                保存并发送魔术包
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Manual Direct/LAN Device Modal */}
      {manualModal && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-ink-900/35 p-4 backdrop-blur-[2px]">
          <div className="w-full max-w-md rounded-2xl border border-chrome-200 bg-white p-6 shadow-popover">
            <div className="flex items-start justify-between">
              <div>
                <h3 className="text-base font-semibold text-ink-900">
                  手动添加直连设备
                </h3>
                <p className="mt-1 text-xs text-ink-500">
                  支持局域网私网 IP（192.168.x.x / 10.x.x.x / 172.16.x.x）或虚拟组网 IP
                </p>
              </div>
              <button
                type="button"
                onClick={() => setManualModal(false)}
                className="rounded-lg p-1 text-ink-400 hover:bg-chrome-100 hover:text-ink-700"
              >
                <X className="h-4 w-4" />
              </button>
            </div>
            <div className="mt-4 space-y-3 text-xs">
              <div>
                <label className="mb-1 block font-medium text-ink-700">设备名称</label>
                <input
                  value={manualDraft.name}
                  onChange={(e) => setManualDraft({ ...manualDraft, name: e.target.value })}
                  placeholder="例如：家里游戏主机"
                  className="w-full rounded-xl border border-chrome-300 bg-chrome-50 px-3 py-2 text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
                />
              </div>
              <div>
                <label className="mb-1 block font-medium text-ink-700">私网 / 局域网 IP</label>
                <input
                  value={manualDraft.ip}
                  onChange={(e) => setManualDraft({ ...manualDraft, ip: e.target.value })}
                  placeholder="例如：192.168.1.50 或 10.126.126.25"
                  className="w-full rounded-xl border border-chrome-300 bg-chrome-50 px-3 py-2 font-mono text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
                />
              </div>
              <div>
                <label className="mb-1 block font-medium text-ink-700">MAC 地址（可选，用于 WOL 唤醒）</label>
                <input
                  value={manualDraft.mac}
                  onChange={(e) => setManualDraft({ ...manualDraft, mac: e.target.value })}
                  placeholder="AA:BB:CC:DD:EE:FF"
                  className="w-full rounded-xl border border-chrome-300 bg-chrome-50 px-3 py-2 font-mono text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
                />
              </div>
            </div>
            <div className="mt-5 flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setManualModal(false)}
                className="rounded-xl border border-chrome-300 bg-white px-4 py-2 text-xs font-medium text-ink-700 hover:bg-chrome-100"
              >
                取消
              </button>
              <button
                type="button"
                onClick={handleAddManualDevice}
                className="rounded-xl bg-brand-600 px-4 py-2 text-xs font-semibold text-white hover:bg-brand-700"
              >
                保存设备
              </button>
            </div>
          </div>
        </div>
      )}

      {/* Quick Launch "+ 添加" Modal */}
      {quickAddModal && (
        <div className="fixed inset-0 z-50 flex items-center justify-center bg-ink-900/35 p-4 backdrop-blur-[2px]">
          <div className="w-full max-w-md rounded-2xl border border-chrome-200 bg-white p-6 shadow-popover">
            <div className="flex items-start justify-between">
              <div>
                <h3 className="text-base font-semibold text-ink-900">
                  添加快速启动项
                </h3>
                <p className="mt-1 text-xs text-ink-500">
                  将保存为自定义场景预设，并立即显示在「快速启动」区域
                </p>
              </div>
              <button
                type="button"
                onClick={() => setQuickAddModal(false)}
                className="rounded-lg p-1 text-ink-400 hover:bg-chrome-100 hover:text-ink-700"
              >
                <X className="h-4 w-4" />
              </button>
            </div>

            <div className="mt-4 space-y-3 text-xs">
              <div>
                <label className="mb-1 block font-medium text-ink-700">
                  启动项名称
                </label>
                <input
                  value={quickDraft.name}
                  onChange={(e) =>
                    setQuickDraft({ ...quickDraft, name: e.target.value })
                  }
                  placeholder="例如：Steam 大屏 / 代码开发 2K"
                  className="w-full rounded-xl border border-chrome-300 bg-chrome-50 px-3 py-2 text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
                />
              </div>
              <div>
                <label className="mb-1 block font-medium text-ink-700">
                  被控端 Sunshine 应用名
                </label>
                <input
                  value={quickDraft.host_app}
                  onChange={(e) =>
                    setQuickDraft({ ...quickDraft, host_app: e.target.value })
                  }
                  placeholder="例如：RL·Steam / RL·Desktop / RL·Game"
                  className="w-full rounded-xl border border-chrome-300 bg-chrome-50 px-3 py-2 font-mono text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
                />
              </div>
              <div className="grid grid-cols-3 gap-2.5">
                <div>
                  <label className="mb-1 block font-medium text-ink-700">
                    分辨率
                  </label>
                  <select
                    value={quickDraft.resolution}
                    onChange={(e) =>
                      setQuickDraft({
                        ...quickDraft,
                        resolution: e.target.value,
                      })
                    }
                    className="w-full rounded-xl border border-chrome-300 bg-chrome-50 px-2.5 py-2 text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
                  >
                    <option value="native">原生</option>
                    <option value="1280x720">720p</option>
                    <option value="1920x1080">1080p</option>
                    <option value="2560x1440">2K</option>
                    <option value="3840x2160">4K</option>
                  </select>
                </div>
                <div>
                  <label className="mb-1 block font-medium text-ink-700">
                    帧率 (FPS)
                  </label>
                  <input
                    type="number"
                    min={30}
                    max={240}
                    value={quickDraft.fps}
                    onChange={(e) =>
                      setQuickDraft({
                        ...quickDraft,
                        fps: Number(e.target.value) || 60,
                      })
                    }
                    className="w-full rounded-xl border border-chrome-300 bg-chrome-50 px-2.5 py-2 font-mono text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
                  />
                </div>
                <div>
                  <label className="mb-1 block font-medium text-ink-700">
                    码率 (Mbps)
                  </label>
                  <input
                    type="number"
                    min={4}
                    max={150}
                    value={quickDraft.bitrateMbps}
                    onChange={(e) =>
                      setQuickDraft({
                        ...quickDraft,
                        bitrateMbps: Number(e.target.value) || 25,
                      })
                    }
                    className="w-full rounded-xl border border-chrome-300 bg-chrome-50 px-2.5 py-2 font-mono text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
                  />
                </div>
              </div>
            </div>

            <div className="mt-5 flex justify-end gap-2">
              <button
                type="button"
                onClick={() => setQuickAddModal(false)}
                className="rounded-xl border border-chrome-300 bg-white px-4 py-2 text-xs font-medium text-ink-700 hover:bg-chrome-100"
              >
                取消
              </button>
              <button
                type="button"
                onClick={handleAddQuickLaunch}
                className="rounded-xl bg-brand-600 px-4 py-2 text-xs font-semibold text-white hover:bg-brand-700"
              >
                添加启动项
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
