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
import { api } from "@/api/tauri";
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
    if (!diagnostics) {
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
    <div className="space-y-6">
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div>
          <h1 className="text-xl font-semibold text-slate-100">一键链路与环境诊断</h1>
          <p className="mt-1 text-xs text-slate-400">
            自动检测 Tailscale UDP 穿透、DERP 延迟、Sunshine 服务、RTX 3070 编码锁定、虚拟显卡与端口冲突
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <select
            value={targetIp}
            onChange={(e) => setTargetIp(e.target.value)}
            className="rounded-lg border border-obsidian-600 bg-obsidian-900 px-3 py-2 text-xs text-slate-200"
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
            className="inline-flex items-center gap-1.5 rounded-lg bg-rhine-amber px-4 py-2 text-xs font-semibold text-obsidian-950 hover:bg-rhine-gold disabled:opacity-50"
          >
            <RefreshCw className={`h-3.5 w-3.5 ${running ? "animate-spin" : ""}`} />
            {running ? "诊断中..." : "重新诊断"}
          </button>

          <button
            type="button"
            disabled={!diagnostics}
            onClick={handleExport}
            className="inline-flex items-center gap-1.5 rounded-lg border border-obsidian-600 bg-obsidian-850 px-3.5 py-2 text-xs text-slate-200 hover:border-rhine-cyan/50 hover:text-rhine-cyan disabled:opacity-40"
          >
            <Archive className="h-3.5 w-3.5" />
            导出脱敏诊断包 (.zip)
          </button>
        </div>
      </div>

      {items.length === 0 ? (
        <div className="rounded-xl border border-obsidian-700 bg-obsidian-900 p-10 text-center text-xs text-slate-400">
          <Activity className="mx-auto mb-2 h-6 w-6 animate-pulse text-rhine-cyan" />
          正在收集本机环境与网络指标...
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
                ? "text-rhine-emerald"
                : item.severity === "warn"
                ? "text-rhine-amber"
                : "text-rhine-rose";
            const borderColor =
              item.severity === "ok"
                ? "border-obsidian-700"
                : item.severity === "warn"
                ? "border-rhine-amber/35"
                : "border-rhine-rose/40";

            return (
              <div
                key={item.id}
                className={`flex flex-wrap items-start justify-between gap-4 rounded-xl border ${borderColor} bg-obsidian-900 p-4`}
              >
                <div className="flex items-start gap-3">
                  <Icon className={`mt-0.5 h-5 w-5 shrink-0 ${iconColor}`} />
                  <div>
                    <div className="text-sm font-semibold text-slate-100">
                      {item.title}
                    </div>
                    <div className="mt-0.5 text-xs text-slate-200">
                      {item.summary}
                    </div>
                    {item.detail && (
                      <div className="mt-1 whitespace-pre-wrap font-mono text-[11px] text-slate-400">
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
                    className="inline-flex shrink-0 items-center gap-1.5 rounded-lg border border-rhine-amber/40 bg-rhine-amber/10 px-3 py-1.5 text-xs font-medium text-rhine-gold hover:bg-rhine-amber/20 disabled:opacity-50"
                  >
                    <Wrench className="h-3.5 w-3.5" />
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
