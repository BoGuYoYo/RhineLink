import { create } from "zustand";
import {
  api,
  isTauriRuntime,
  type AppConfig,
  type DetectedTools,
  type DiagnosticsReport,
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
  hostInfo: HostRuntimeInfo | null;
  session: SessionSnapshot;
  transfers: TransferProgress[];
  runtimeProgress: Record<string, RuntimeDownloadProgress>;
  diagnostics: DiagnosticsReport | null;
  pendingTrusts: PendingTrustRequest[];
  toasts: ToastItem[];
  showWizard: boolean;

  pushToast: (level: ToastItem["level"], text: string) => void;
  dismissToast: (id: string) => void;
  setShowWizard: (show: boolean) => void;

  bootstrap: () => Promise<void>;
  refreshDevices: () => Promise<void>;
  refreshHostInfo: () => Promise<void>;
  refreshTools: () => Promise<void>;
  saveConfig: (cfg: AppConfig) => Promise<void>;
  toggleHost: (enabled: boolean) => Promise<void>;
  connect: (params: {
    hostIp: string;
    hostName: string;
    profileId: string;
    overrides?: ProfileOverrides;
    autoPair?: boolean;
  }) => Promise<boolean>;
  disconnect: (quitRemote?: boolean) => Promise<void>;
  saveProfile: (profile: Profile) => Promise<void>;
  deleteProfile: (profileId: string) => Promise<void>;
  respondTrust: (requestId: string, approve: boolean) => Promise<void>;
  runDiagnostics: (targetIp?: string) => Promise<DiagnosticsReport | null>;

  // 事件推送更新器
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

export const useAppStore = create<AppStore>((set, get) => ({
  initialized: false,
  loadingDevices: false,
  config: null,
  tools: null,
  tailscale: null,
  hostInfo: null,
  session: DEFAULT_SESSION,
  transfers: [],
  runtimeProgress: {},
  diagnostics: null,
  pendingTrusts: [],
  toasts: [],
  showWizard: false,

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

  bootstrap: async () => {
    if (!isTauriRuntime()) {
      set({ initialized: true });
      return;
    }
    try {
      const [config, tools, session, hostInfo] = await Promise.all([
        api.getConfig(),
        api.detectTools(),
        api.getSessionState(),
        api.getHostRuntimeInfo(),
      ]);
      const shouldShowWizard = !config.onboarding_completed;
      set({
        config,
        tools,
        session,
        hostInfo,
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
      set({ tailscale: snap, loadingDevices: false });
    } catch (err) {
      set({ loadingDevices: false });
      get().pushToast("warn", `刷新 Tailscale 设备失败: ${String(err)}`);
    }
  },

  refreshHostInfo: async () => {
    if (!isTauriRuntime()) return;
    try {
      const info = await api.getHostRuntimeInfo();
      set({ hostInfo: info, pendingTrusts: info.pending_trusts });
    } catch (err) {
      get().pushToast("error", `读取 Host 状态失败: ${String(err)}`);
    }
  },

  refreshTools: async () => {
    if (!isTauriRuntime()) return;
    const tools = await api.detectTools();
    set({ tools });
  },

  saveConfig: async (cfg) => {
    const saved = await api.updateConfig(cfg);
    set({ config: saved });
    get().pushToast("success", "配置已保存");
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

  connect: async (params) => {
    try {
      const snap = await api.connectHost(params);
      set({ session: snap });
      get().pushToast(
        "success",
        `正在连接 ${params.hostName}（耗时 ${snap.connect_ms ?? 0}ms）`
      );
      return true;
    } catch (err) {
      get().pushToast("error", `连接失败: ${String(err)}`);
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
    const list = await api.saveProfile(profile);
    set((s) => (s.config ? { config: { ...s.config, profile: list } } : s));
    get().pushToast("success", `预设「${profile.name}」已保存`);
  },

  deleteProfile: async (profileId) => {
    const list = await api.deleteProfile(profileId);
    set((s) => (s.config ? { config: { ...s.config, profile: list } } : s));
    get().pushToast("info", "自定义预设已删除");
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

  applyTailscaleSnapshot: (snap) => set({ tailscale: snap }),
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
