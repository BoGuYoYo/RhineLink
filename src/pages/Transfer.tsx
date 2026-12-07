import { useEffect, useState } from "react";
import { useLocation } from "react-router-dom";
import { open } from "@tauri-apps/plugin-dialog";
import { CheckCircle2, FileUp, XCircle } from "lucide-react";
import { api, isTauriRuntime, type TsPeer } from "@/api/tauri";
import { useAppStore } from "@/stores/appStore";
import { InsetGroup, PageHeader, Pill, SettingRow, Switch } from "@/components/ui";

function formatBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  if (n < 1024 * 1024 * 1024) return `${(n / (1024 * 1024)).toFixed(1)} MB`;
  return `${(n / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

export function Transfer() {
  const location = useLocation();
  const { tailscale, selectedDeviceIp, transfers, upsertTransferProgress, pushToast } =
    useAppStore();
  const peers = tailscale?.peers ?? [];
  const statePeer = (location.state as { targetPeer?: TsPeer } | null)?.targetPeer;

  const [targetIp, setTargetIp] = useState(
    statePeer?.ip4 ?? selectedDeviceIp ?? peers.find((p) => p.online)?.ip4 ?? ""
  );
  const [fallbackTaildrop, setFallbackTaildrop] = useState(true);
  const [sending, setSending] = useState(false);

  useEffect(() => {
    if (targetIp || peers.length === 0) return;
    const preferred =
      (selectedDeviceIp && peers.find((p) => p.ip4 === selectedDeviceIp)?.ip4) ||
      peers.find((p) => p.online)?.ip4 ||
      peers[0]?.ip4 ||
      "";
    if (preferred) setTargetIp(preferred);
  }, [peers, selectedDeviceIp, targetIp]);

  const selectedPeer = peers.find((p) => p.ip4 === targetIp);

  const handlePickAndSend = async () => {
    if (!targetIp) {
      pushToast("warn", "请先选择目标设备");
      return;
    }
    if (!isTauriRuntime()) {
      pushToast("warn", "请在桌面端窗口中选择文件");
      return;
    }

    let picked: string | string[] | null = null;
    try {
      picked = await open({ multiple: true, title: "选择文件" });
    } catch (err) {
      pushToast("error", String(err));
      return;
    }
    if (!picked) return;
    const files = Array.isArray(picked) ? picked : [picked];

    setSending(true);
    try {
      for (const filePath of files) {
        const res = await api.sendFile({
          filePath,
          hostIp: targetIp,
          hostName: selectedPeer?.hostname ?? targetIp,
          fallbackTaildrop,
        });
        upsertTransferProgress(res);
        pushToast("success", `已发送 ${res.filename}`);
      }
    } catch (err) {
      pushToast("error", String(err));
    } finally {
      setSending(false);
    }
  };

  return (
    <div className="mx-auto max-w-[720px] space-y-5">
      <PageHeader title="文件传输" />

      <InsetGroup>
        <SettingRow label="目标设备">
          <select
            value={targetIp}
            onChange={(e) => setTargetIp(e.target.value)}
            className="h-8 max-w-[200px] rounded-control bg-chrome-100 px-2 text-body text-ink-900 focus:bg-white"
          >
            <option value="">选择设备</option>
            {peers.map((p) => (
              <option key={p.id} value={p.ip4}>
                {p.hostname}
                {p.online ? "" : " · 离线"}
              </option>
            ))}
          </select>
        </SettingRow>
        <SettingRow label="Taildrop 兜底" hint="主通道不可达时启用">
          <Switch checked={fallbackTaildrop} onChange={setFallbackTaildrop} />
        </SettingRow>
      </InsetGroup>

      {/* 干净的拖拽/选择区 */}
      <button
        type="button"
        disabled={sending}
        onClick={handlePickAndSend}
        className="press flex w-full flex-col items-center justify-center gap-3 rounded-group border border-dashed border-chrome-300 bg-white py-12 shadow-card hover:border-brand-500 disabled:opacity-50"
      >
        <span className="flex h-11 w-11 items-center justify-center rounded-2xl bg-brand-50 text-brand-600">
          <FileUp className="h-5 w-5" strokeWidth={2} />
        </span>
        <span className="text-body font-medium text-ink-900">
          {sending ? "传输中…" : "选择文件发送"}
        </span>
        <span className="text-caption text-ink-400">支持多选 · 端到端加密</span>
      </button>

      {transfers.length > 0 && (
        <InsetGroup title="传输">
          {transfers.map((t) => (
            <div key={t.transfer_id} className="space-y-2 px-3.5 py-3">
              <div className="flex items-center gap-2">
                {t.status === "completed" ? (
                  <CheckCircle2 className="h-4 w-4 shrink-0 text-system-green" strokeWidth={2} />
                ) : t.status === "failed" ? (
                  <XCircle className="h-4 w-4 shrink-0 text-system-red" strokeWidth={2} />
                ) : (
                  <FileUp className="h-4 w-4 shrink-0 animate-pulse text-brand-600" strokeWidth={2} />
                )}
                <span className="min-w-0 flex-1 truncate text-body text-ink-900">
                  {t.filename}
                </span>
                <Pill tone={t.method === "taildrop" ? "neutral" : "brand"}>
                  {t.method === "taildrop" ? "Taildrop" : "直传"}
                </Pill>
                <span className="font-mono text-caption text-ink-400 tabular-nums">
                  {t.percent.toFixed(0)}%
                </span>
              </div>
              <div className="h-1 overflow-hidden rounded-pill bg-chrome-200">
                <div
                  className={`h-full transition-[width] duration-200 ${
                    t.status === "failed"
                      ? "bg-system-red"
                      : t.status === "completed"
                      ? "bg-system-green"
                      : "bg-brand-600"
                  }`}
                  style={{ width: `${Math.min(100, Math.max(2, t.percent))}%` }}
                />
              </div>
              <p className="font-mono text-caption text-ink-400 tabular-nums">
                {formatBytes(t.bytes_sent)} / {formatBytes(t.total_bytes)}
                {t.message ? ` · ${t.message}` : ""}
              </p>
            </div>
          ))}
        </InsetGroup>
      )}
    </div>
  );
}
