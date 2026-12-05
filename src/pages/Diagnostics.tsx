import { useEffect, useState } from "react";
import {
  Activity,
  AlertTriangle,
  Archive,
  CheckCircle2,
  RefreshCw,
  Wrench,
  XCircle,
} from "lucide-react";
import { api, isTauriRuntime } from "@/api/tauri";
import { useAppStore } from "@/stores/appStore";

export function Diagnostics() {
  const { diagnostics, tailscale, runDiagnostics, pushToast } = useAppStore();
  const [targetIp, setTargetIp] = useState("");
  const [running, setRunning] = useState(false);
  const [fixingId, setFixingId] = useState<string | null>(null);

  const handleRun = async () => {
    setRunning(true);
    await runDiagnostics(targetIp || undefined);
    setRunning(false);
  };

  useEffect(() => {
    if (!diagnostics && isTauriRuntime()) {
      handleRun();
    }
  }, []);

  const handleFix = async (itemId: string, fixAction: string) => {
    setFixingId(itemId);
    try {
      const msg = await api.applyDiagnosticFix(fixAction);
      pushToast("success", msg);
      await handleRun();
    } catch (err) {
      pushToast("error", String(err));
    } finally {
      setFixingId(null);
    }
  };

  const handleExport = async () => {
    if (!diagnostics) return;
    try {
      const zipPath = await api.exportDiagnosticsBundle(diagnostics);
      pushToast("success", `脱敏诊断包已导出至: ${zipPath}`);
    } catch (err) {
      pushToast("error", `导出诊断包失败: ${String(err)}`);
    }
  };

  const items = diagnostics?.items ?? [];

  return (
    <div className="mx-auto max-w-4xl space-y-6">
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div>
          <h1 className="text-[20px] font-bold tracking-tight text-ink-900">
            一键链路与环境诊断
          </h1>
          <p className="mt-0.5 text-xs text-ink-500">
            自动检测 EasyTier / 局域网 / Tailscale 穿透与 NAT 类型、Sunshine 运行状态、物理编码显卡锁定与端口冲突
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <select
            value={targetIp}
            onChange={(e) => setTargetIp(e.target.value)}
            className="rounded-xl border border-chrome-300 bg-chrome-50 px-3 py-2 text-xs text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
          >
            <option value="">仅诊断本机环境</option>
            {(tailscale?.peers ?? []).map((p) => (
              <option key={p.id} value={p.ip4}>
                同时测速: {p.hostname} ({p.ip4})
              </option>
            ))}
          </select>

          <button
            type="button"
            disabled={running}
            onClick={handleRun}
            className="inline-flex items-center gap-1.5 rounded-xl bg-brand-600 px-4 py-2 text-xs font-semibold text-white transition hover:bg-brand-700 disabled:opacity-50"
          >
            <RefreshCw
              className={`h-3.5 w-3.5 ${running ? "animate-spin" : ""}`}
              strokeWidth={1.75}
            />
            {running ? "诊断中..." : "开始诊断"}
          </button>

          <button
            type="button"
            disabled={!diagnostics}
            onClick={handleExport}
            className="inline-flex items-center gap-1.5 rounded-xl border border-chrome-300 bg-white px-3.5 py-2 text-xs font-medium text-ink-700 transition hover:border-brand-500 hover:text-brand-600 disabled:opacity-40"
          >
            <Archive className="h-3.5 w-3.5" strokeWidth={1.75} />
            导出脱敏诊断包 (.zip)
          </button>
        </div>
      </div>

      {items.length === 0 ? (
        <div className="rounded-2xl border border-dashed border-chrome-300 bg-chrome-50/70 p-12 text-center text-xs text-ink-500">
          <Activity
            className={`mx-auto mb-2.5 h-6 w-6 text-brand-600 ${
              running ? "animate-pulse" : ""
            }`}
            strokeWidth={1.75}
          />
          {running
            ? "正在收集本机运行环境与 Tailscale 网络指标..."
            : "点击上方「开始诊断」检查本机 Tailscale 穿透、Sunshine 状态与硬件编码配置"}
        </div>
      ) : (
        <div className="space-y-3">
          {items.map((item) => {
            const Icon =
              item.severity === "ok"
                ? CheckCircle2
                : item.severity === "warn"
                ? AlertTriangle
                : XCircle;
            const iconColor =
              item.severity === "ok"
                ? "text-emerald-600"
                : item.severity === "warn"
                ? "text-amber-500"
                : "text-rose-600";
            const borderColor =
              item.severity === "ok"
                ? "border-chrome-200 bg-white"
                : item.severity === "warn"
                ? "border-amber-200 bg-amber-50/40"
                : "border-rose-200 bg-rose-50/40";

            return (
              <div
                key={item.id}
                className={`flex flex-wrap items-start justify-between gap-4 rounded-2xl border p-4 shadow-card ${borderColor}`}
              >
                <div className="flex items-start gap-3">
                  <Icon
                    className={`mt-0.5 h-5 w-5 shrink-0 ${iconColor}`}
                    strokeWidth={1.75}
                  />
                  <div>
                    <div className="text-sm font-semibold text-ink-900">
                      {item.title}
                    </div>
                    <div className="mt-0.5 text-xs text-ink-700">
                      {item.summary}
                    </div>
                    {item.detail && (
                      <div className="mt-1.5 whitespace-pre-wrap rounded-lg bg-chrome-100/80 px-2.5 py-1.5 font-mono text-[11px] text-ink-500">
                        {item.detail}
                      </div>
                    )}
                  </div>
                </div>

                {item.fix_action && (
                  <button
                    type="button"
                    disabled={fixingId === item.id}
                    onClick={() => handleFix(item.id, item.fix_action!)}
                    className="inline-flex shrink-0 items-center gap-1.5 rounded-xl border border-brand-200 bg-brand-50 px-3 py-1.5 text-xs font-semibold text-brand-700 transition hover:bg-brand-100 disabled:opacity-50"
                  >
                    <Wrench className="h-3.5 w-3.5" strokeWidth={1.75} />
                    {fixingId === item.id
                      ? "修复中..."
                      : item.fix_label ?? "一键修复"}
                  </button>
                )}
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}
