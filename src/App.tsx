import { useEffect, useRef } from "react";
import { BrowserRouter, Route, Routes, useNavigate } from "react-router-dom";
import { X } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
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
import { WindowTitleBar } from "@/components/WindowTitleBar";
import { Connect } from "@/pages/Connect";
import { Devices } from "@/pages/Devices";
import { Diagnostics } from "@/pages/Diagnostics";
import { HostSettings } from "@/pages/HostSettings";
import { Network } from "@/pages/Network";
import { Profiles } from "@/pages/Profiles";
import { Settings } from "@/pages/Settings";
import { Transfer } from "@/pages/Transfer";
import { useAppStore } from "@/stores/appStore";
import { SPRING, motionTransition, prefersReducedMotion } from "@/components/ui";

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
      api.onEvent<RuntimeDownloadProgress>("runtime://progress", applyRuntimeProgress),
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

  const reduced = prefersReducedMotion();

  return (
    <div className="flex h-full bg-chrome-100 text-ink-900">
      <Sidebar />

      {/* 主内容区：浅灰画布衬托白色分组卡片，顶部无缝集成拖拽与窗口控制 */}
      <main className="relative flex min-w-0 flex-1 flex-col overflow-hidden bg-chrome-100">
        <WindowTitleBar />
        <div className="min-h-0 flex-1 overflow-y-auto px-7 pb-16 pt-2">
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
        </div>
      </main>

      <SessionBar />
      <SetupWizard />
      <TrustModal />

      {/* Toast：右上角通知位（位于窗口控制键下方，与底部 SessionBar 零碰撞） */}
      <div className="pointer-events-none fixed right-5 top-11 z-40 flex w-80 flex-col gap-2">
        <AnimatePresence initial={false}>
          {toasts.map((t) => {
            const tone =
              t.level === "success"
                ? "text-[#248A3D]"
                : t.level === "warn"
                ? "text-[#B26A00]"
                : t.level === "error"
                ? "text-system-red"
                : "text-brand-700";
            return (
              <motion.div
                key={t.id}
                layout={!reduced}
                initial={reduced ? { opacity: 0 } : { opacity: 0, y: -10, scale: 0.96 }}
                animate={reduced ? { opacity: 1 } : { opacity: 1, y: 0, scale: 1 }}
                exit={reduced ? { opacity: 0 } : { opacity: 0, y: -8, scale: 0.96 }}
                transition={motionTransition(SPRING)}
                className={`material-popover pointer-events-auto flex items-start justify-between gap-2.5 rounded-xl px-3.5 py-2.5 text-body ${tone}`}
              >
                <span className="leading-snug">{t.text}</span>
                <button
                  type="button"
                  onClick={() => dismissToast(t.id)}
                  className="press shrink-0 opacity-50 hover:opacity-100"
                  aria-label="关闭提示"
                >
                  <X className="h-3.5 w-3.5" strokeWidth={2} />
                </button>
              </motion.div>
            );
          })}
        </AnimatePresence>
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
