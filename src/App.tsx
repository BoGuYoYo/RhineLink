import { useEffect, useRef } from "react";
import { BrowserRouter, Route, Routes, useNavigate } from "react-router-dom";
import { Bell, RefreshCw, Server, Sparkles, X } from "lucide-react";
import {
  api,
  type AppConfig,
  type PendingTrustRequest,
  type RuntimeDownloadProgress,
  type SessionSnapshot,
  type TailscaleSnapshot,
  type TransferProgress,
} from "@/api/tauri";
import { SessionBar } from "@/components/SessionBar";
import { SetupWizard } from "@/components/SetupWizard";
import { Sidebar } from "@/components/Sidebar";
import { TrustModal } from "@/components/TrustModal";
import { Connect } from "@/pages/Connect";
import { Devices } from "@/pages/Devices";
import { Diagnostics } from "@/pages/Diagnostics";
import { HostSettings } from "@/pages/HostSettings";
import { Network } from "@/pages/Network";
import { Profiles } from "@/pages/Profiles";
import { Settings } from "@/pages/Settings";
import { Transfer } from "@/pages/Transfer";
import { useAppStore } from "@/stores/appStore";

function BrandMark() {
  return (
    <svg
      viewBox="0 0 28 28"
      className="h-6 w-6 shrink-0"
      aria-hidden="true"
    >
      <defs>
        <linearGradient id="rl-brand-a" x1="0" y1="0" x2="1" y2="1">
          <stop offset="0%" stopColor="#38BDF8" />
          <stop offset="100%" stopColor="#2563EB" />
        </linearGradient>
        <linearGradient id="rl-brand-b" x1="0" y1="1" x2="1" y2="0">
          <stop offset="0%" stopColor="#1D4ED8" />
          <stop offset="100%" stopColor="#60A5FA" />
        </linearGradient>
      </defs>
      <polygon points="3,7 14,3 14,15 5,19" fill="url(#rl-brand-a)" />
      <polygon points="14,13 25,9 23,21 14,25" fill="url(#rl-brand-b)" />
    </svg>
  );
}

function AppShell() {
  const navigate = useNavigate();
  const navigateRef = useRef(navigate);
  navigateRef.current = navigate;

  const {
    bootstrap,
    applyConfig,
    applyTailscaleSnapshot,
    applySessionSnapshot,
    upsertTransferProgress,
    applyRuntimeProgress,
    pushPendingTrust,
    toggleHost,
    refreshDevices,
    loadingDevices,
    hostInfo,
    pendingTrusts,
    setShowWizard,
    connect,
    toasts,
    dismissToast,
  } = useAppStore();

  useEffect(() => {
    bootstrap();

    const unlisteners: Array<Promise<() => void>> = [
      api.onEvent<AppConfig>("config://updated", applyConfig),
      api.onEvent<TailscaleSnapshot>("devices://updated", applyTailscaleSnapshot),
      api.onEvent<SessionSnapshot>("session://state", applySessionSnapshot),
      api.onEvent<TransferProgress>("transfer://progress", upsertTransferProgress),
      api.onEvent<RuntimeDownloadProgress>(
        "runtime://progress",
        applyRuntimeProgress
      ),
      api.onEvent<PendingTrustRequest>("agent://trust-request", pushPendingTrust),
      api.onEvent<string>("tray://navigate", (path) => navigateRef.current(path)),
      api.onEvent<void>("tray://toggle-host", () => {
        toggleHost(!(useAppStore.getState().hostInfo?.agent_running ?? false));
      }),
      api.onEvent<string>("tray://quick-connect", (profileId) => {
        const st = useAppStore.getState();
        const recent = st.config?.devices[0];
        if (recent) {
          connect({
            hostIp: recent.ts_ip,
            hostName: recent.name,
            profileId,
            autoPair: true,
          });
        } else {
          navigateRef.current("/");
        }
      }),
    ];

    return () => {
      for (const p of unlisteners) {
        p.then((fn) => fn()).catch(() => {});
      }
    };
  }, []);

  return (
    <div className="flex h-full flex-col bg-chrome-100 text-ink-900">
      {/* Compact Top Chrome Bar */}
      <header className="flex h-12 shrink-0 select-none items-center justify-between bg-chrome-100 px-4">
        <button
          type="button"
          onClick={() => navigate("/")}
          className="flex items-center gap-2.5 rounded-lg px-1 py-1 text-left transition hover:bg-chrome-200/60"
        >
          <BrandMark />
          <span className="text-[15px] font-semibold tracking-tight text-ink-900">
            RhineLink
          </span>
        </button>

        <div className="flex items-center gap-1">
          <button
            type="button"
            onClick={() => refreshDevices()}
            disabled={loadingDevices}
            title="刷新 Tailscale 设备列表"
            aria-label="刷新设备列表"
            className="flex h-8 w-8 items-center justify-center rounded-lg text-ink-700 transition hover:bg-chrome-200 hover:text-ink-900 disabled:opacity-50"
          >
            <RefreshCw
              className={`h-4 w-4 ${loadingDevices ? "animate-spin" : ""}`}
              strokeWidth={1.75}
            />
          </button>

          <button
            type="button"
            onClick={() => navigate("/host")}
            title={
              pendingTrusts.length > 0
                ? `${pendingTrusts.length} 条待审批互信请求`
                : "互信与通知"
            }
            aria-label="互信通知"
            className="relative flex h-8 w-8 items-center justify-center rounded-lg text-ink-700 transition hover:bg-chrome-200 hover:text-ink-900"
          >
            <Bell className="h-4 w-4" strokeWidth={1.75} />
            {pendingTrusts.length > 0 && (
              <span className="absolute right-1 top-1 flex h-3.5 min-w-[14px] items-center justify-center rounded-full bg-rose-500 px-1 text-[9px] font-bold text-white">
                {pendingTrusts.length}
              </span>
            )}
          </button>

          <button
            type="button"
            onClick={() => navigate("/host")}
            title={
              hostInfo?.agent_running
                ? `Host Agent 运行中 (${hostInfo.agent_address ?? ":47100"})`
                : "Host Agent 未运行，点击配置被控端"
            }
            aria-label="被控端状态"
            className="relative flex h-8 w-8 items-center justify-center rounded-lg text-ink-700 transition hover:bg-chrome-200 hover:text-ink-900"
          >
            <Server className="h-4 w-4" strokeWidth={1.75} />
            <span
              className={`absolute bottom-1.5 right-1.5 h-2 w-2 rounded-full border border-chrome-100 ${
                hostInfo?.agent_running ? "bg-emerald-500" : "bg-chrome-400"
              }`}
            />
          </button>

          <button
            type="button"
            onClick={() => setShowWizard(true)}
            title="运行环境引导向导"
            aria-label="运行环境引导"
            className="flex h-8 w-8 items-center justify-center rounded-lg text-ink-700 transition hover:bg-chrome-200 hover:text-brand-600"
          >
            <Sparkles className="h-4 w-4" strokeWidth={1.75} />
          </button>
        </div>
      </header>

      {/* Main Split Shell */}
      <div className="flex min-h-0 flex-1">
        <Sidebar />

        <div className="flex min-w-0 flex-1 flex-col overflow-hidden rounded-tl-xl border-l border-t border-chrome-200 bg-white">
          <SessionBar />
          <main className="flex-1 overflow-y-auto px-7 py-6">
            <Routes>
              <Route path="/" element={<Devices />} />
              <Route path="/network" element={<Network />} />
              <Route path="/connect/:ip" element={<Connect />} />
              <Route path="/profiles" element={<Profiles />} />
              <Route path="/host" element={<HostSettings />} />
              <Route path="/transfer" element={<Transfer />} />
              <Route path="/diagnostics" element={<Diagnostics />} />
              <Route path="/settings" element={<Settings />} />
            </Routes>
          </main>
        </div>
      </div>

      <SetupWizard />
      <TrustModal />

      {/* Light Toast Stack */}
      <div className="pointer-events-none fixed bottom-4 right-4 z-50 flex w-80 flex-col gap-2">
        {toasts.map((t) => {
          const styles =
            t.level === "success"
              ? "border-emerald-200 bg-white text-emerald-700"
              : t.level === "warn"
              ? "border-amber-200 bg-white text-amber-800"
              : t.level === "error"
              ? "border-rose-200 bg-white text-rose-700"
              : "border-brand-100 bg-white text-brand-700";

          return (
            <div
              key={t.id}
              className={`pointer-events-auto flex items-start justify-between gap-2.5 rounded-xl border px-3.5 py-2.5 text-xs shadow-popover ${styles}`}
            >
              <span className="leading-relaxed">{t.text}</span>
              <button
                type="button"
                onClick={() => dismissToast(t.id)}
                className="shrink-0 opacity-60 transition hover:opacity-100"
                aria-label="关闭提示"
              >
                <X className="h-3.5 w-3.5" strokeWidth={1.75} />
              </button>
            </div>
          );
        })}
      </div>
    </div>
  );
}

export default function App() {
  return (
    <BrowserRouter>
      <AppShell />
    </BrowserRouter>
  );
}
