import { useEffect, useState } from "react";
import {
  AlertTriangle,
  Archive,
  CheckCircle2,
  ChevronRight,
  RefreshCw,
  XCircle,
} from "lucide-react";
import { api, isTauriRuntime } from "@/api/tauri";
import { useAppStore } from "@/stores/appStore";
import { InsetGroup, PageHeader, SpringButton } from "@/components/ui";

export function Diagnostics() {
  const { diagnostics, tailscale, runDiagnostics, pushToast } = useAppStore();
  const [targetIp, setTargetIp] = useState("");
  const [running, setRunning] = useState(false);
  const [fixingId, setFixingId] = useState<string | null>(null);
  const [expandedIds, setExpandedIds] = useState<Record<string, boolean>>({});

  const handleRun = async () => {
    setRunning(true);
    await runDiagnostics(targetIp || undefined);
    setRunning(false);
  };

  useEffect(() => {
    if (!diagnostics && isTauriRuntime()) handleRun();
  }, []);

  const handleFix = async (itemId: string, fixAction: string) => {
    setFixingId(itemId);
    try {
      pushToast("success", await api.applyDiagnosticFix(fixAction));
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
      pushToast("success", `已导出至 ${zipPath}`);
    } catch (err) {
      pushToast("error", String(err));
    }
  };

  const items = diagnostics?.items ?? [];
  const okCount = items.filter((i) => i.severity === "ok").length;
  const issueCount = items.length - okCount;

  return (
    <div className="mx-auto max-w-[720px] space-y-5">
      <PageHeader
        title="链路诊断"
        actions={
          <>
            <SpringButton
              variant="secondary"
              disabled={!diagnostics}
              onClick={handleExport}
            >
              <Archive className="h-3.5 w-3.5" strokeWidth={2} />
              导出诊断包
            </SpringButton>
            <SpringButton variant="primary" disabled={running} onClick={handleRun}>
              <RefreshCw
                className={`h-3.5 w-3.5 ${running ? "animate-spin" : ""}`}
                strokeWidth={2}
              />
              {running ? "诊断中" : "诊断"}
            </SpringButton>
          </>
        }
      />

      <InsetGroup>
        <div className="flex items-center justify-between gap-3 px-3.5 py-3">
          <span className="text-body text-ink-900">
            {items.length === 0 ? (
              running ? (
                "正在检查…"
              ) : (
                "尚未诊断"
              )
            ) : issueCount === 0 ? (
              `${okCount} 项全部正常`
            ) : (
              <>
                {okCount} 项正常 ·{" "}
                <span className="font-medium text-[#B26A00]">{issueCount} 项需处理</span>
              </>
            )}
          </span>
          <select
            value={targetIp}
            onChange={(e) => setTargetIp(e.target.value)}
            className="h-8 rounded-control bg-chrome-100 px-2 text-body text-ink-900 focus:bg-white"
          >
            <option value="">仅本机</option>
            {(tailscale?.peers ?? []).map((p) => (
              <option key={p.id} value={p.ip4}>
                {p.hostname}
              </option>
            ))}
          </select>
        </div>
      </InsetGroup>

      {items.length > 0 && (
        <InsetGroup>
          {items.map((item) => {
            const Icon =
              item.severity === "ok"
                ? CheckCircle2
                : item.severity === "warn"
                ? AlertTriangle
                : XCircle;
            const tone =
              item.severity === "ok"
                ? "text-system-green"
                : item.severity === "warn"
                ? "text-system-amber"
                : "text-system-red";
            const isOk = item.severity === "ok";
            const hasDetail = Boolean(item.detail);
            const isExpanded = expandedIds[item.id] ?? !isOk;
            const toggleDetail = () => {
              if (!hasDetail) return;
              setExpandedIds((prev) => ({ ...prev, [item.id]: !isExpanded }));
            };

            return (
              <div key={item.id} className="px-3.5 py-2.5">
                <div className="flex items-center gap-2.5">
                  <button
                    type="button"
                    disabled={!hasDetail}
                    onClick={toggleDetail}
                    aria-expanded={hasDetail ? isExpanded : undefined}
                    className={`flex min-w-0 flex-1 items-center gap-2.5 text-left ${
                      hasDetail ? "cursor-pointer" : "cursor-default"
                    }`}
                  >
                    <Icon className={`h-4 w-4 shrink-0 ${tone}`} strokeWidth={2} />
                    <span className="min-w-0 flex-1">
                      <span className="block truncate text-body text-ink-900">
                        {item.title}
                      </span>
                      {item.summary && (
                        <span className="block truncate text-caption text-ink-500 tabular-nums">
                          {item.summary}
                        </span>
                      )}
                    </span>
                    {hasDetail && (
                      <ChevronRight
                        className={`h-3.5 w-3.5 shrink-0 text-ink-400 transition-transform ${
                          isExpanded ? "rotate-90" : ""
                        }`}
                        strokeWidth={2}
                      />
                    )}
                  </button>
                  {item.fix_action && (
                    <SpringButton
                      variant="secondary"
                      size="sm"
                      disabled={fixingId === item.id}
                      onClick={() => handleFix(item.id, item.fix_action!)}
                    >
                      {fixingId === item.id ? "修复中" : item.fix_label ?? "修复"}
                    </SpringButton>
                  )}
                </div>
                {isExpanded && item.detail && (
                  <pre className="mt-2 whitespace-pre-wrap rounded-control bg-chrome-100 p-2 font-mono text-caption text-ink-500">
                    {item.detail}
                  </pre>
                )}
              </div>
            );
          })}
        </InsetGroup>
      )}
    </div>
  );
}
