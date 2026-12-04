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
    <div className="flex items-center justify-between border-b border-rhine-cyan/30 bg-obsidian-850 px-5 py-2.5 text-sm">
      <div className="flex items-center gap-3">
        <span className="flex h-2.5 w-2.5 animate-pulse rounded-full bg-rhine-emerald" />
        <Radio className="h-4 w-4 text-rhine-cyan" />
        <span className="font-medium text-slate-100">
          {stateLabel[session.state] ?? session.state}
        </span>
        <span className="text-slate-400">·</span>
        <span className="font-mono text-xs text-rhine-gold">
          {session.host_name ?? session.host_ip}
        </span>
        {session.profile_name && (
          <span className="rounded bg-obsidian-800 px-2 py-0.5 text-xs text-slate-300">
            {session.profile_name} ({session.app_name})
          </span>
        )}
        {session.state === "streaming" && (
          <span className="font-mono text-xs text-slate-400 tabular-nums">
            {mins}:{secs}
            {session.connect_ms != null ? ` · 建连 ${session.connect_ms}ms` : ""}
          </span>
        )}
      </div>

      <div className="flex items-center gap-2">
        <button
          type="button"
          onClick={() => disconnect(false)}
          className="inline-flex items-center gap-1.5 rounded-md border border-obsidian-600 bg-obsidian-800 px-3 py-1 text-xs font-medium text-slate-200 hover:border-rhine-rose/50 hover:text-rhine-rose"
        >
          <Square className="h-3 w-3" />
          断开画面
        </button>
        <button
          type="button"
          onClick={() => disconnect(true)}
          className="inline-flex items-center gap-1.5 rounded-md border border-rhine-rose/40 bg-rhine-rose/10 px-3 py-1 text-xs font-medium text-rhine-rose hover:bg-rhine-rose/20"
        >
          <XCircle className="h-3.5 w-3.5" />
          结束远程应用
        </button>
      </div>
    </div>
  );
}
