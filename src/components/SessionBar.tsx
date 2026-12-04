import { useEffect, useState } from "react";
import { Radio, Square, XCircle } from "lucide-react";
import { useAppStore } from "@/stores/appStore";

export function SessionBar() {
  const { session, disconnect } = useAppStore();
  const [elapsedSec, setElapsedSec] = useState(0);

  useEffect(() => {
    if (session.state !== "streaming" || !session.started_at) {
      setElapsedSec(0);
      return;
    }
    const startMs = new Date(session.started_at).getTime();
    const tick = () => {
      setElapsedSec(Math.max(0, Math.floor((Date.now() - startMs) / 1000)));
    };
    tick();
    const id = window.setInterval(tick, 1000);
    return () => window.clearInterval(id);
  }, [session.state, session.started_at]);

  if (session.state === "idle") return null;

  const mins = String(Math.floor(elapsedSec / 60)).padStart(2, "0");
  const secs = String(elapsedSec % 60).padStart(2, "0");

  const stateLabel: Record<string, string> = {
    pairing: "免 PIN 自动配对中...",
    starting: "正在启动 Moonlight 串流...",
    streaming: "串流进行中",
    ending: "正在断开会话...",
  };

  return (
    <div className="flex flex-wrap items-center justify-between gap-3 border-b border-brand-100 bg-brand-50/90 px-6 py-2.5 text-xs">
      <div className="flex flex-wrap items-center gap-2.5">
        <span className="h-2 w-2 animate-pulse rounded-full bg-emerald-500" />
        <Radio className="h-4 w-4 text-brand-600" strokeWidth={1.75} />
        <span className="font-semibold text-ink-900">
          {stateLabel[session.state] ?? session.state}
        </span>
        <span className="text-ink-400">·</span>
        <span className="font-mono font-medium text-brand-700">
          {session.host_name ?? session.host_ip}
        </span>
        {session.profile_name && (
          <span className="rounded-md border border-brand-100 bg-white px-2 py-0.5 text-[11px] font-medium text-ink-700">
            {session.profile_name} ({session.app_name})
          </span>
        )}
        {session.state === "streaming" && (
          <span className="font-mono text-[11px] text-ink-500 tabular-nums">
            {mins}:{secs}
            {session.connect_ms != null ? ` · 建连 ${session.connect_ms}ms` : ""}
          </span>
        )}
      </div>

      <div className="flex items-center gap-2">
        <button
          type="button"
          onClick={() => disconnect(false)}
          className="inline-flex items-center gap-1.5 rounded-lg border border-chrome-300 bg-white px-3 py-1.5 text-xs font-medium text-ink-700 transition hover:border-rose-300 hover:text-rose-600"
        >
          <Square className="h-3 w-3" strokeWidth={1.75} />
          断开画面
        </button>
        <button
          type="button"
          onClick={() => disconnect(true)}
          className="inline-flex items-center gap-1.5 rounded-lg border border-rose-200 bg-rose-50 px-3 py-1.5 text-xs font-medium text-rose-600 transition hover:bg-rose-100"
        >
          <XCircle className="h-3.5 w-3.5" strokeWidth={1.75} />
          结束远程应用
        </button>
      </div>
    </div>
  );
}
