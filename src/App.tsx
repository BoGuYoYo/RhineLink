import { useEffect } from "react";
import { BrowserRouter, Route, Routes, useNavigate } from "react-router-dom";
import { X } from "lucide-react";
import {
  api,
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
import { Profiles } from "@/pages/Profiles";
import { Settings } from "@/pages/Settings";
import { Transfer } from "@/pages/Transfer";
import { useAppStore } from "@/stores/appStore";

function AppShell() {
  const navigate = useNavigate();
  const {
    bootstrap,
    applyTailscaleSnapshot,
    applySessionSnapshot,
    upsertTransferProgress,
    applyRuntimeProgress,
    pushPendingTrust,
    toggleHost,
    hostInfo,
    config,
    connect,
    toasts,
    dismissToast,
  } = useAppStore();

  useEffect(() => {
    bootstrap();

    const unlisteners: Array<Promise<() => void>> = [
      api.onEvent<TailscaleSnapshot>("devices://updated", applyTailscaleSnapshot),
      api.onEvent<SessionSnapshot>("session://state", applySessionSnapshot),
      api.onEvent<TransferProgress>("transfer://progress", upsertTransferProgress),
      api.onEvent<RuntimeDownloadProgress>("runtime://progress", applyRuntimeProgress),
      api.onEvent<PendingTrustRequest>("agent://trust-request", pushPendingTrust),
      api.onEvent<string>("tray://navigate", (path) => navigate(path)),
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
          navigate("/");
        }
      }),
    ];

    return () => {
      for (const p of unlisteners) {
        p.then((fn) => fn()).catch(() => {});
      }
    };
  }, []);

  void hostInfo;
  void config;

  return (
    <div className="flex h-full bg-obsidian-950 text-slate-100">
      <Sidebar />
      <div className="flex min-w-0 flex-1 flex-col">
        <SessionBar />
        <main className="flex-1 overflow-y-auto p-6">
          <Routes>
            <Route path="/" element={<Devices />} />
            <Route path="/connect/:ip" element={<Connect />} />
            <Route path="/profiles" element={<Profiles />} />
            <Route path="/host" element={<HostSettings />} />
            <Route path="/transfer" element={<Transfer />} />
            <Route path="/diagnostics" element={<Diagnostics />} />
            <Route path="/settings" element={<Settings />} />
          </Routes>
        </main>
      </div>

      <SetupWizard />
      <TrustModal />

      {/* Toast Stack */}
      <div className="pointer-events-none fixed bottom-4 right-4 z-50 flex w-80 flex-col gap-2">
        {toasts.map((t) => {
          const styles =
            t.level === "success"
              ? "border-rhine-emerald/40 bg-obsidian-900 text-rhine-emerald"
              : t.level === "warn"
              ? "border-rhine-amber/40 bg-obsidian-900 text-rhine-gold"
              : t.level === "error"
              ? "border-rhine-rose/50 bg-obsidian-900 text-rhine-rose"
              : "border-rhine-cyan/40 bg-obsidian-900 text-rhine-cyan";

          return (
            <div
              key={t.id}
              className={`pointer-events-auto flex items-start justify-between gap-2 rounded-lg border px-3.5 py-2.5 text-xs shadow-xl ${styles}`}
            >
              <span className="leading-relaxed">{t.text}</span>
              <button
                type="button"
                onClick={() => dismissToast(t.id)}
                className="shrink-0 opacity-70 hover:opacity-100"
              >
                <X className="h-3.5 w-3.5" />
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
