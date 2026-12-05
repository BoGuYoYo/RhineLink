import { create } from "zustand";
import {
  api,
  DEFAULT_EASYTIER_PUBLIC_NODES,
  isTauriRuntime,
  type AppConfig,
  type DetectedTools,
  type DiagnosticsReport,
  type EasyTierRuntimeStatus,
  type HostRuntimeInfo,
  type PendingTrustRequest,
  type Profile,
  type ProfileOverrides,
  type RuntimeDownloadProgress,
  type SessionSnapshot,
  type TailscaleSnapshot,
  type TransferProgress,
} from "@/api/tauri";

export interface ToastItem {
  id: string;
  level: "info" | "success" | "warn" | "error";
  text: string;
}

interface AppStore {
  initialized: boolean;
  loadingDevices: boolean;
  config: AppConfig | null;
  tools: DetectedTools | null;
  tailscale: TailscaleSnapshot | null;
  easytierStatus: EasyTierRuntimeStatus | null;
  hostInfo: HostRuntimeInfo | null;
  session: SessionSnapshot;
  transfers: TransferProgress[];
  runtimeProgress: Record<string, RuntimeDownloadProgress>;
  diagnostics: DiagnosticsReport | null;
  pendingTrusts: PendingTrustRequest[];
  toasts: ToastItem[];
  showWizard: boolean;
  selectedDeviceIp: string | null;
  devicesViewMode: "detail" | "all";
  lastConnectError: string | null;

  pushToast: (level: ToastItem["level"], text: string) => void;
  dismissToast: (id: string) => void;
  setShowWizard: (show: boolean) => void;
  selectDevice: (ip: string) => void;
  setDevicesViewMode: (mode: "detail" | "all") => void;

  bootstrap: () => Promise<void>;
  refreshDevices: () => Promise<void>;
  refreshHostInfo: () => Promise<void>;
  refreshEasyTierStatus: () => Promise<void>;
  refreshTools: () => Promise<void>;
  saveConfig: (cfg: AppConfig) => Promise<boolean>;
  toggleHost: (enabled: boolean) => Promise<void>;
  toggleEasyTier: (start: boolean) => Promise<boolean>;
  connect: (params: {
    hostIp: string;
    hostName: string;
    profileId: string;
    overrides?: ProfileOverrides;
    autoPair?: boolean;
  }) => Promise<boolean>;
  disconnect: (quitRemote?: boolean) => Promise<void>;
  saveProfile: (profile: Profile) => Promise<boolean>;
  deleteProfile: (profileId: string) => Promise<boolean>;
  respondTrust: (requestId: string, approve: boolean) => Promise<void>;
  runDiagnostics: (targetIp?: string) => Promise<DiagnosticsReport | null>;

  // 事件推送更新器
  applyConfig: (cfg: AppConfig) => void;
  applyTailscaleSnapshot: (snap: TailscaleSnapshot) => void;
  applySessionSnapshot: (snap: SessionSnapshot) => void;
  upsertTransferProgress: (p: TransferProgress) => void;
  applyRuntimeProgress: (p: RuntimeDownloadProgress) => void;
  pushPendingTrust: (req: PendingTrustRequest) => void;
}

const DEFAULT_SESSION: SessionSnapshot = {
  state: "idle",
  host_ip: null,
  host_name: null,
  profile_id: null,
  profile_name: null,
  app_name: null,
  started_at: null,
  connect_ms: null,
  pid: null,
  last_error: null,
};

function createDevPreviewState(): Partial<AppStore> | null {
  if (!import.meta.env.DEV || typeof window === "undefined") return null;
  const params = new URLSearchParams(window.location.search);
  if (params.get("preview") !== "demo") return null;

  const demoConfig: AppConfig = {
    version: 2,
    role: ["host", "client"],
    autostart: true,
    language: "zh-CN",
    log_level: "info",
    hotkey: "Ctrl+Alt+Shift+R",
    onboarding_completed: true,
    network_mode: "easytier",
    easytier: {
      enabled: true,
      network_name: "rhine-home702",
      public_nodes: [...DEFAULT_EASYTIER_PUBLIC_NODES],
      virtual_ipv4: "",
      rpc_port: 15898,
      latency_first: true,
      enable_kcp_proxy: false,
      private_mode: false,
    },
    github_mirror: "",
    paths: {
      easytier:
        "C:\\Users\\Demo\\AppData\\Local\\RhineLink\\bundled-runtime\\easytier\\easytier-core.exe",
      tailscale: "",
      sunshine:
        "C:\\Users\\Demo\\AppData\\Local\\RhineLink\\bundled-runtime\\sunshine\\sunshine.exe",
      moonlight:
        "C:\\Users\\Demo\\AppData\\Local\\RhineLink\\bundled-runtime\\moonlight\\Moonlight.exe",
    },
    host: {
      enabled: true,
      agent_port: 47100,
      adapter_name: "NVIDIA GeForce RTX 4070",
      output_name: "\\\\.\\DISPLAY1",
      virtual_display: "parsec",
      download_dir: "%USERPROFILE%\\Downloads\\RhineLink",
      allowed_download_roots: ["%USERPROFILE%\\Downloads\\RhineLink"],
      sunshine_user: "rhinelink",
      expose_device_fingerprint: false,
    },
    client: {
      default_profile: "office",
      clipboard_sync: "both",
      show_session_overlay: true,
    },
    devices: [
      {
        name: "702-25",
        ts_ip: "10.126.126.25",
        mac: "AA:BB:CC:DD:EE:25",
        wol_relay: "",
        last_profile: "office",
        last_connected_at: "2026-12-05T02:00:00Z",
        manual: false,
      },
    ],
    profile: [
      {
        id: "office",
        name: "办公清晰",
        description: "原生分辨率 + YUV 4:4:4 锐利文字 + 绝对鼠标指针",
        builtin: true,
        resolution: "native",
        fps: 60,
        bitrate_kbps: 20000,
        codec: "HEVC",
        yuv444: true,
        vsync: true,
        frame_pacing: true,
        absolute_mouse: true,
        display_mode: "borderless",
        capture_system_keys: "fullscreen",
        audio_config: "stereo",
        multi_controller: false,
        background_gamepad: false,
        performance_overlay: false,
        quit_after: false,
        keep_awake: true,
        host_app: "RL·Desktop",
        host_actions: ["keep_awake"],
      },
      {
        id: "game",
        name: "游戏高刷",
        description: "1080p 120fps 低延迟 + 关闭 V-Sync + 手柄直通",
        builtin: true,
        resolution: "1920x1080",
        fps: 120,
        bitrate_kbps: 80000,
        codec: "HEVC",
        yuv444: false,
        vsync: false,
        frame_pacing: false,
        absolute_mouse: false,
        display_mode: "fullscreen",
        capture_system_keys: "fullscreen",
        audio_config: "stereo",
        multi_controller: true,
        background_gamepad: true,
        performance_overlay: false,
        quit_after: false,
        keep_awake: true,
        host_app: "RL·Game",
        host_actions: ["keep_awake", "high_perf_power"],
      },
      {
        id: "weak",
        name: "弱网流畅",
        description: "720p 60fps 6Mbps 适合中继或移动网络",
        builtin: true,
        resolution: "1280x720",
        fps: 60,
        bitrate_kbps: 6000,
        codec: "HEVC",
        yuv444: false,
        vsync: true,
        frame_pacing: true,
        absolute_mouse: true,
        display_mode: "windowed",
        capture_system_keys: "never",
        audio_config: "stereo",
        multi_controller: false,
        background_gamepad: false,
        performance_overlay: false,
        quit_after: false,
        keep_awake: true,
        host_app: "RL·Desktop",
        host_actions: ["keep_awake"],
      },
    ],
    trusted_clients: [
      {
        key_id: "a1b2c3d4e5f60708",
        name: "HUAWEIMATEBOOK",
        public_key_b64: "demo-key",
        added_at: "2026-12-04T12:00:00Z",
      },
    ],
  };

  const demoTailscale: TailscaleSnapshot = {
    version: "EasyTier 2.6.4",
    backend_state: "Running",
    logged_in: true,
    self_node: {
      id: "self-1",
      hostname: "WORKSTATION",
      dns_name: "rhine-home702.easytier",
      ip4: "10.126.126.12",
      os: "easytier",
      online: true,
      is_self: true,
      last_seen: null,
      link: { kind: "direct", endpoint: "local" },
      latency_ms: 0,
      rhinelink: null,
    },
    peers: [
      {
        id: "p1",
        hostname: "702-25",
        dns_name: "rhine-home702.easytier",
        ip4: "10.126.126.25",
        os: "windows",
        online: true,
        is_self: false,
        last_seen: null,
        link: { kind: "direct", endpoint: "easytier/udp" },
        latency_ms: 8,
        rhinelink: {
          hostname: "702-25",
          version: "0.1.0",
          sunshine_ready: true,
          paired_with_client: true,
          trusted: true,
          capabilities: ["sunshine-pin", "displays", "clipboard", "files", "power"],
          mac_address: "AA:BB:CC:DD:EE:25",
          gpu_name: "NVIDIA GeForce RTX 4070",
        },
      },
      {
        id: "p2",
        hostname: "HUAWEIMATEBOOK",
        dns_name: "rhine-home702.easytier",
        ip4: "10.126.126.38",
        os: "windows",
        online: true,
        is_self: false,
        last_seen: null,
        link: { kind: "relay", region: "ET·relay(1)" },
        latency_ms: 42,
        rhinelink: {
          hostname: "HUAWEIMATEBOOK",
          version: "0.1.0",
          sunshine_ready: false,
          paired_with_client: false,
          trusted: false,
          capabilities: ["trust"],
          mac_address: null,
          gpu_name: null,
        },
      },
      {
        id: "p3",
        hostname: "S-44",
        dns_name: "rhine-home702.easytier",
        ip4: "10.126.126.44",
        os: "windows",
        online: false,
        is_self: false,
        last_seen: "2026-12-04T20:10:00Z",
        link: { kind: "unknown" },
        latency_ms: null,
        rhinelink: null,
      },
    ],
  };

  const demoEasyTierStatus: EasyTierRuntimeStatus = {
    running: true,
    elevated_supervisor: true,
    version: "EasyTier 2.6.4",
    virtual_ipv4: "10.126.126.12",
    hostname: "WORKSTATION",
    network_name: "rhine-home702",
    has_secret: true,
    nat_type: "PortRestricted",
    peer_count: 3,
    rpc_port: 15898,
    connectors: [
      { url: DEFAULT_EASYTIER_PUBLIC_NODES[0], status: "connected" },
      { url: DEFAULT_EASYTIER_PUBLIC_NODES[1], status: "connected" },
    ],
    last_error: null,
  };

  const demoHostInfo: HostRuntimeInfo = {
    agent_running: true,
    agent_address: "10.126.126.12:47100",
    key_id: "9f8e7d6c5b4a3210",
    public_key_b64: "demo-host-pub",
    sunshine_service: {
      installed: false,
      running: true,
      state_text: "便携托管运行中",
    },
    sunshine_creds_configured: true,
    primary_mac: "10:20:30:40:50:60",
    gpus: [
      {
        name: "NVIDIA GeForce RTX 4070",
        dedicated_vram_mb: 12288,
        is_virtual: false,
        supports_nvenc: true,
        supports_av1_encode: true,
        recommended: true,
      },
    ],
    displays: [
      {
        device_name: "\\\\.\\DISPLAY1",
        adapter_name: "NVIDIA GeForce RTX 4070",
        is_primary: true,
        is_virtual: false,
        width: 2560,
        height: 1440,
        refresh_hz: 144,
        max_refresh_hz: 165,
      },
    ],
    pending_trusts: [],
  };

  const demoTools: DetectedTools = {
    easytier: {
      name: "EasyTier",
      found: true,
      managed: true,
      path: demoConfig.paths.easytier,
      source: "bundled_runtime",
      winget_id: "",
      download_url: "https://github.com/EasyTier/EasyTier/releases",
    },
    tailscale: {
      name: "Tailscale",
      found: false,
      managed: false,
      path: null,
      source: "missing",
      winget_id: "Tailscale.Tailscale",
      download_url: "https://tailscale.com/download/windows",
    },
    sunshine: {
      name: "Sunshine",
      found: true,
      managed: true,
      path: demoConfig.paths.sunshine,
      source: "bundled_runtime",
      winget_id: "LizardByte.Sunshine",
      download_url: "https://github.com/SunshineStream/Sunshine/releases",
    },
    moonlight: {
      name: "Moonlight",
      found: true,
      managed: true,
      path: demoConfig.paths.moonlight,
      source: "bundled_runtime",
      winget_id: "MoonlightGameStreamingProject.Moonlight",
      download_url: "https://github.com/moonlight-stream/moonlight-qt/releases",
    },
  };

  return {
    initialized: true,
    config: demoConfig,
    tools: demoTools,
    tailscale: demoTailscale,
    easytierStatus: demoEasyTierStatus,
    hostInfo: demoHostInfo,
    selectedDeviceIp: "10.126.126.25",
    devicesViewMode: "detail",
  };
}

function resolveSelectedIp(
  current: string | null,
  snap: TailscaleSnapshot | null
): string | null {
  const peers = snap?.peers ?? [];
  if (peers.length === 0) return null;
  if (current && peers.some((p) => p.ip4 === current)) return current;
  return peers.find((p) => p.online)?.ip4 ?? peers[0].ip4;
}

export const useAppStore = create<AppStore>((set, get) => ({
  initialized: false,
  loadingDevices: false,
  config: null,
  tools: null,
  tailscale: null,
  easytierStatus: null,
  hostInfo: null,
  session: DEFAULT_SESSION,
  transfers: [],
  runtimeProgress: {},
  diagnostics: null,
  pendingTrusts: [],
  toasts: [],
  showWizard: false,
  selectedDeviceIp: null,
  devicesViewMode: "detail",
  lastConnectError: null,

  pushToast: (level, text) => {
    const id = `${Date.now()}-${Math.random().toString(36).slice(2, 7)}`;
    set((s) => ({ toasts: [...s.toasts.slice(-4), { id, level, text }] }));
    setTimeout(() => {
      get().dismissToast(id);
    }, 5000);
  },

  dismissToast: (id) =>
    set((s) => ({ toasts: s.toasts.filter((t) => t.id !== id) })),

  setShowWizard: (show) => set({ showWizard: show }),

  selectDevice: (ip) =>
    set({ selectedDeviceIp: ip, devicesViewMode: "detail" }),

  setDevicesViewMode: (mode) => set({ devicesViewMode: mode }),

  bootstrap: async () => {
    if (!isTauriRuntime()) {
      const demo = createDevPreviewState();
      if (demo) {
        set(demo);
      } else {
        set({ initialized: true });
      }
      return;
    }
    try {
      const [config, tools, session, hostInfo, easytierStatus] =
        await Promise.all([
          api.getConfig(),
          api.detectTools(),
          api.getSessionState(),
          api.getHostRuntimeInfo(),
          api.getEasyTierStatus().catch(() => null),
        ]);
      const shouldShowWizard = !config.onboarding_completed;
      set({
        config,
        tools,
        session,
        hostInfo,
        easytierStatus,
        pendingTrusts: hostInfo.pending_trusts,
        showWizard: shouldShowWizard,
        initialized: true,
      });
      await get().refreshDevices();
    } catch (err) {
      get().pushToast("error", `初始化失败: ${String(err)}`);
      set({ initialized: true });
    }
  },

  refreshDevices: async () => {
    if (!isTauriRuntime()) return;
    set({ loadingDevices: true });
    try {
      const snap = await api.refreshTailscaleDevices();
      set((s) => ({
        tailscale: snap,
        loadingDevices: false,
        selectedDeviceIp: resolveSelectedIp(s.selectedDeviceIp, snap),
      }));
    } catch (err) {
      set({ loadingDevices: false });
      get().pushToast("warn", `刷新设备失败: ${String(err)}`);
    }
  },

  refreshHostInfo: async () => {
    if (!isTauriRuntime()) return;
    try {
      const info = await api.getHostRuntimeInfo();
      set({ hostInfo: info, pendingTrusts: info.pending_trusts });
    } catch (err) {
      get().pushToast("error", `读取主机状态失败: ${String(err)}`);
    }
  },

  refreshEasyTierStatus: async () => {
    if (!isTauriRuntime()) return;
    try {
      const st = await api.getEasyTierStatus();
      set({ easytierStatus: st });
    } catch {
      // ignore transient poll errors
    }
  },

  refreshTools: async () => {
    if (!isTauriRuntime()) return;
    try {
      const tools = await api.detectTools();
      set({ tools });
    } catch (err) {
      get().pushToast("error", `探测运行环境失败: ${String(err)}`);
    }
  },

  saveConfig: async (cfg) => {
    try {
      if (!isTauriRuntime()) {
        set({ config: cfg });
        get().pushToast("success", "配置已更新");
        return true;
      }
      const saved = await api.updateConfig(cfg);
      set({ config: saved });
      get().pushToast("success", "配置已保存");
      return true;
    } catch (err) {
      get().pushToast("error", `保存配置失败: ${String(err)}`);
      return false;
    }
  },

  toggleHost: async (enabled) => {
    try {
      const info = await api.toggleHostAgent(enabled);
      const cfg = await api.getConfig();
      set({ hostInfo: info, config: cfg });
      get().pushToast(
        "success",
        enabled
          ? `Host Agent 已启动 (${info.agent_address ?? ":47100"})`
          : "Host Agent 已停止"
      );
    } catch (err) {
      get().pushToast("error", `切换 Host 状态失败: ${String(err)}`);
    }
  },

  toggleEasyTier: async (start) => {
    try {
      if (!isTauriRuntime()) {
        set((s) => ({
          easytierStatus: s.easytierStatus
            ? { ...s.easytierStatus, running: start }
            : null,
        }));
        get().pushToast("success", start ? "内置 EasyTier 已启动" : "内置 EasyTier 已停止");
        return true;
      }
      const status = await api.toggleEasyTier(start);
      set({ easytierStatus: status });
      await Promise.all([get().refreshDevices(), get().refreshHostInfo()]);
      const connCount = (status.connectors ?? []).filter(
        (c) => c.status === "connected"
      ).length;
      if (!start) {
        get().pushToast("success", "EasyTier 组网已停止，虚拟网卡已自动清理");
      } else if (status.virtual_ipv4) {
        get().pushToast(
          "success",
          `EasyTier 组网已就绪（虚拟 IP: ${status.virtual_ipv4}，已连通 ${connCount} 个节点）`
        );
      } else if (connCount > 0) {
        get().pushToast(
          "info",
          `EasyTier 已连通 ${connCount} 个公共节点，正在分配虚拟 IP...`
        );
      } else {
        get().pushToast(
          "warn",
          "EasyTier 已启动，但公共节点暂未连通（DHCP 无法分配 IP），请查看节点状态或点击「恢复推荐公共节点」"
        );
      }
      return true;
    } catch (err) {
      get().pushToast("error", `切换 EasyTier 失败: ${String(err)}`);
      return false;
    }
  },

  connect: async (params) => {
    set({ lastConnectError: null });
    try {
      const snap = await api.connectHost(params);
      set({ session: snap, lastConnectError: null });
      get().pushToast(
        "success",
        `正在连接 ${params.hostName}（耗时 ${snap.connect_ms ?? 0}ms）`
      );
      return true;
    } catch (err) {
      const raw = String(err);
      set({ lastConnectError: raw });
      const isPairRequired =
        raw.includes("NEED_TRUST_OR_PAIR:") ||
        raw.includes("NEED_PAIR_HOST_UNREADY:") ||
        raw.includes("NEED_MANUAL_PAIR:");
      const cleaned = raw
        .replace(/^(?:.*?)(NEED_TRUST_OR_PAIR|NEED_PAIR_HOST_UNREADY|NEED_MANUAL_PAIR):/, "")
        .trim();
      get().pushToast(
        isPairRequired ? "warn" : "error",
        isPairRequired ? cleaned : `连接失败: ${cleaned}`
      );
      return false;
    }
  },

  disconnect: async (quitRemote = false) => {
    try {
      await api.disconnectSession(quitRemote);
      set({ session: DEFAULT_SESSION });
      get().pushToast("info", "已断开串流会话");
    } catch (err) {
      get().pushToast("error", `断开失败: ${String(err)}`);
    }
  },

  saveProfile: async (profile) => {
    try {
      if (!isTauriRuntime()) {
        set((s) => {
          if (!s.config) return s;
          const exists = s.config.profile.some((p) => p.id === profile.id);
          const nextList = exists
            ? s.config.profile.map((p) => (p.id === profile.id ? profile : p))
            : [...s.config.profile, profile];
          return { config: { ...s.config, profile: nextList } };
        });
        get().pushToast("success", `预设「${profile.name}」已保存`);
        return true;
      }
      const list = await api.saveProfile(profile);
      set((s) => (s.config ? { config: { ...s.config, profile: list } } : s));
      get().pushToast("success", `预设「${profile.name}」已保存`);
      return true;
    } catch (err) {
      get().pushToast("error", `保存预设失败: ${String(err)}`);
      return false;
    }
  },

  deleteProfile: async (profileId) => {
    try {
      const list = await api.deleteProfile(profileId);
      set((s) => (s.config ? { config: { ...s.config, profile: list } } : s));
      get().pushToast("info", "自定义预设已删除");
      return true;
    } catch (err) {
      get().pushToast("error", `删除预设失败: ${String(err)}`);
      return false;
    }
  },

  respondTrust: async (requestId, approve) => {
    try {
      await api.respondTrustRequest(requestId, approve);
      set((s) => ({
        pendingTrusts: s.pendingTrusts.filter((r) => r.request_id !== requestId),
      }));
      const cfg = await api.getConfig();
      set({ config: cfg });
      get().pushToast("success", approve ? "已批准设备互信" : "已拒绝互信请求");
    } catch (err) {
      get().pushToast("error", `处理互信请求失败: ${String(err)}`);
    }
  },

  runDiagnostics: async (targetIp) => {
    try {
      const report = await api.runDiagnostics(targetIp);
      set({ diagnostics: report });
      return report;
    } catch (err) {
      get().pushToast("error", `执行诊断失败: ${String(err)}`);
      return null;
    }
  },

  applyConfig: (cfg) => set({ config: cfg }),

  applyTailscaleSnapshot: (snap) =>
    set((s) => ({
      tailscale: snap,
      selectedDeviceIp: resolveSelectedIp(s.selectedDeviceIp, snap),
    })),

  applySessionSnapshot: (snap) => {
    set({ session: snap });
    if (snap.state === "idle" && snap.last_error) {
      get().pushToast("warn", snap.last_error);
    }
  },

  upsertTransferProgress: (p) =>
    set((s) => {
      const exists = s.transfers.some((x) => x.transfer_id === p.transfer_id);
      if (exists) {
        return {
          transfers: s.transfers.map((x) =>
            x.transfer_id === p.transfer_id ? p : x
          ),
        };
      }
      return { transfers: [p, ...s.transfers].slice(0, 50) };
    }),

  applyRuntimeProgress: (p) =>
    set((s) => ({
      runtimeProgress: { ...s.runtimeProgress, [p.component]: p },
    })),

  pushPendingTrust: (req) =>
    set((s) => ({
      pendingTrusts: [
        req,
        ...s.pendingTrusts.filter((x) => x.request_id !== req.request_id),
      ],
    })),
}));
