import { useEffect, useState } from "react";
import { useLocation } from "react-router-dom";
import { open } from "@tauri-apps/plugin-dialog";
import { CheckCircle2, FileUp, FolderSync, XCircle } from "lucide-react";
import { api, isTauriRuntime, type TsPeer } from "@/api/tauri";
import { useAppStore } from "@/stores/appStore";

function formatBytes(n: number): string {
  if (n < 1024) return `${n} B`;
  if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
  if (n < 1024 * 1024 * 1024) return `${(n / (1024 * 1024)).toFixed(1)} MB`;
  return `${(n / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

export function Transfer() {
  const location = useLocation();
  const {
    tailscale,
    selectedDeviceIp,
    transfers,
    upsertTransferProgress,
    pushToast,
  } = useAppStore();
  const peers = tailscale?.peers ?? [];
  const statePeer = (location.state as { targetPeer?: TsPeer } | null)
    ?.targetPeer;

  const [targetIp, setTargetIp] = useState(
    statePeer?.ip4 ??
      selectedDeviceIp ??
      peers.find((p) => p.online)?.ip4 ??
      ""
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
      pushToast("warn", "请先选择一个在线的目标设备");
      return;
    }
    if (!isTauriRuntime()) {
      pushToast("warn", "请在桌面端窗口中选择文件发送");
      return;
    }

    let picked: string | string[] | null = null;
    try {
      picked = await open({
        multiple: true,
        title: "选择要发送到远程主机的文件",
      });
    } catch (err) {
      pushToast("error", `打开文件选择框失败: ${String(err)}`);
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
      pushToast("error", `文件发送失败: ${String(err)}`);
    } finally {
      setSending(false);
    }
  };

  return (
    <div className="mx-auto max-w-4xl space-y-6">
      <div>
        <h1 className="text-[20px] font-bold tracking-tight text-ink-900">
          局域与内网文件传输
        </h1>
        <p className="mt-0.5 text-xs text-ink-500">
          主通道采用 Host Agent 4MB 分片校验上传（落地至被控端 Downloads\RhineLink），不可达时可自动切换 Taildrop 兜底
        </p>
      </div>

      {/* Target selector & upload zone */}
      <div className="rounded-2xl border border-chrome-200 bg-white p-5 shadow-card">
        <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
          <div>
            <label className="mb-1 block text-xs font-medium text-ink-700">
              目标主机
            </label>
            <select
              value={targetIp}
              onChange={(e) => setTargetIp(e.target.value)}
              className="w-full rounded-xl border border-chrome-300 bg-chrome-50 px-3 py-2 text-xs text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
            >
              <option value="">选择 Tailscale 目标设备</option>
              {peers.map((p) => (
                <option key={p.id} value={p.ip4}>
                  {p.hostname} ({p.ip4}) {p.online ? "· 在线" : "· 离线"}
                </option>
              ))}
            </select>
          </div>

          <div className="flex items-end pb-1">
            <label className="flex items-center gap-2 text-xs text-ink-700">
              <input
                type="checkbox"
                checked={fallbackTaildrop}
                onChange={(e) => setFallbackTaildrop(e.target.checked)}
                className="accent-brand-600"
              />
              Agent 不可达时自动切换 Tailscale Taildrop 兜底
            </label>
          </div>
        </div>

        <button
          type="button"
          disabled={sending}
          onClick={handlePickAndSend}
          className="mt-5 flex w-full flex-col items-center justify-center rounded-2xl border-2 border-dashed border-chrome-300 bg-chrome-50/70 py-12 text-center transition hover:border-brand-500 hover:bg-brand-50/40 disabled:opacity-50"
        >
          <span className="flex h-12 w-12 items-center justify-center rounded-2xl bg-brand-50 text-brand-600">
            <FileUp className="h-6 w-6" strokeWidth={1.75} />
          </span>
          <div className="mt-3 text-sm font-semibold text-ink-900">
            {sending ? "正在分片传输中..." : "点击选择本地文件开始发送（支持多选）"}
          </div>
          <div className="mt-1 text-xs text-ink-500">
            每片 4MB + SHA-256 逐片校验，全程加密运行在 EasyTier / 局域网 / Tailscale 私网通道内
          </div>
        </button>
      </div>

      {/* Queue / History */}
      <div className="rounded-2xl border border-chrome-200 bg-white p-5 shadow-card">
        <div className="mb-3 flex items-center gap-2 text-sm font-semibold text-ink-900">
          <FolderSync className="h-4 w-4 text-brand-600" strokeWidth={1.75} />
          传输队列与历史
        </div>

        {transfers.length === 0 ? (
          <div className="py-8 text-center text-xs text-ink-400">
            暂无传输记录
          </div>
        ) : (
          <div className="space-y-3">
            {transfers.map((t) => (
              <div
                key={t.transfer_id}
                className="rounded-xl border border-chrome-200 bg-chrome-50/70 p-3.5 text-xs"
              >
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex items-center gap-2">
                    {t.status === "completed" ? (
                      <CheckCircle2
                        className="h-4 w-4 text-emerald-600"
                        strokeWidth={1.75}
                      />
                    ) : t.status === "failed" ? (
                      <XCircle
                        className="h-4 w-4 text-rose-600"
                        strokeWidth={1.75}
                      />
                    ) : (
                      <FolderSync
                        className="h-4 w-4 animate-spin text-brand-600"
                        strokeWidth={1.75}
                      />
                    )}
                    <span className="font-semibold text-ink-900">
                      {t.filename}
                    </span>
                    <span className="rounded-md bg-brand-50 px-1.5 py-0.5 font-mono text-[10px] font-medium text-brand-700">
                      {t.method === "taildrop" ? "Taildrop" : "Agent 4MB分片"}
                    </span>
                  </div>
                  <span className="font-mono text-ink-500 tabular-nums">
                    {formatBytes(t.bytes_sent)} / {formatBytes(t.total_bytes)} (
                    {t.percent.toFixed(0)}%)
                  </span>
                </div>

                <div className="mt-2 h-1.5 overflow-hidden rounded-full bg-chrome-200">
                  <div
                    className={`h-full transition-all ${
                      t.status === "failed"
                        ? "bg-rose-500"
                        : t.status === "completed"
                        ? "bg-emerald-500"
                        : "bg-brand-600"
                    }`}
                    style={{
                      width: `${Math.min(100, Math.max(2, t.percent))}%`,
                    }}
                  />
                </div>

                {t.message && (
                  <div className="mt-1.5 text-[11px] text-ink-500">
                    {t.message}
                  </div>
                )}
              </div>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}
