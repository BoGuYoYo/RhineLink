import { useState } from "react";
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
  const { tailscale, transfers, upsertTransferProgress, pushToast } =
    useAppStore();
  const peers = tailscale?.peers ?? [];
  const statePeer = (location.state as { targetPeer?: TsPeer } | null)
    ?.targetPeer;

  const [targetIp, setTargetIp] = useState(
    statePeer?.ip4 ?? peers.find((p) => p.online)?.ip4 ?? ""
  );
  const [fallbackTaildrop, setFallbackTaildrop] = useState(true);
  const [sending, setSending] = useState(false);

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
    const picked = await open({
      multiple: true,
      title: "选择要发送到远程主机的文件",
    });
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
    <div className="space-y-6">
      <div>
        <h1 className="text-xl font-semibold text-slate-100">局域/内网文件传输</h1>
        <p className="mt-1 text-xs text-slate-400">
          主通道采用 Host Agent 4MB 分片校验上传（落地至被控端 Downloads\RhineLink），不可达时可自动切换 Taildrop 兜底
        </p>
      </div>

      {/* Target selector & upload zone */}
      <div className="rounded-xl border border-obsidian-700 bg-obsidian-900 p-5">
        <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
          <div>
            <label className="mb-1 block text-xs text-slate-400">目标主机</label>
            <select
              value={targetIp}
              onChange={(e) => setTargetIp(e.target.value)}
              className="w-full rounded-lg border border-obsidian-600 bg-obsidian-950 px-3 py-2 text-xs text-slate-100"
            >
              <option value="">-- 选择 Tailscale 目标设备 --</option>
              {peers.map((p) => (
                <option key={p.id} value={p.ip4}>
                  {p.hostname} ({p.ip4}) {p.online ? "· 在线" : "· 离线"}
                </option>
              ))}
            </select>
          </div>

          <div className="flex items-end">
            <label className="flex items-center gap-2 text-xs text-slate-300">
              <input
                type="checkbox"
                checked={fallbackTaildrop}
                onChange={(e) => setFallbackTaildrop(e.target.checked)}
                className="accent-rhine-amber"
              />
              Agent 不可达时自动切换 Tailscale Taildrop 兜底
            </label>
          </div>
        </div>

        <button
          type="button"
          disabled={sending}
          onClick={handlePickAndSend}
          className="mt-5 flex w-full flex-col items-center justify-center rounded-xl border-2 border-dashed border-obsidian-600 bg-obsidian-950/70 py-10 text-center transition hover:border-rhine-amber/60 hover:bg-obsidian-950 disabled:opacity-50"
        >
          <FileUp className="h-8 w-8 text-rhine-amber" />
          <div className="mt-2.5 text-sm font-medium text-slate-100">
            {sending ? "正在分片传输中..." : "点击选择本地文件开始发送（支持多选）"}
          </div>
          <div className="mt-1 text-xs text-slate-400">
            每片 4MB + SHA-256 逐片校验，全程加密运行在 Tailscale WireGuard 隧道内
          </div>
        </button>
      </div>

      {/* Queue / History */}
      <div className="rounded-xl border border-obsidian-700 bg-obsidian-900 p-5">
        <div className="mb-3 flex items-center gap-2 text-sm font-semibold text-slate-100">
          <FolderSync className="h-4 w-4 text-rhine-cyan" />
          传输队列与历史
        </div>

        {transfers.length === 0 ? (
          <div className="py-6 text-center text-xs text-slate-500">
            暂无传输记录
          </div>
        ) : (
          <div className="space-y-3">
            {transfers.map((t) => (
              <div
                key={t.transfer_id}
                className="rounded-lg border border-obsidian-800 bg-obsidian-950 p-3.5 text-xs"
              >
                <div className="flex items-center justify-between gap-2">
                  <div className="flex items-center gap-2">
                    {t.status === "completed" ? (
                      <CheckCircle2 className="h-4 w-4 text-rhine-emerald" />
                    ) : t.status === "failed" ? (
                      <XCircle className="h-4 w-4 text-rhine-rose" />
                    ) : (
                      <FolderSync className="h-4 w-4 animate-spin text-rhine-cyan" />
                    )}
                    <span className="font-medium text-slate-100">
                      {t.filename}
                    </span>
                    <span className="rounded bg-obsidian-800 px-1.5 py-0.5 font-mono text-[10px] text-rhine-cyan">
                      {t.method === "taildrop" ? "Taildrop" : "Agent 4MB分片"}
                    </span>
                  </div>
                  <span className="font-mono text-slate-400 tabular-nums">
                    {formatBytes(t.bytes_sent)} / {formatBytes(t.total_bytes)} (
                    {t.percent.toFixed(0)}%)
                  </span>
                </div>

                <div className="mt-2 h-1.5 overflow-hidden rounded-full bg-obsidian-800">
                  <div
                    className={`h-full transition-all ${
                      t.status === "failed"
                        ? "bg-rhine-rose"
                        : t.status === "completed"
                        ? "bg-rhine-emerald"
                        : "bg-rhine-amber"
                    }`}
                    style={{ width: `${Math.min(100, Math.max(2, t.percent))}%` }}
                  />
                </div>

                {t.message && (
                  <div className="mt-1.5 text-[11px] text-slate-400">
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
