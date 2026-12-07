import { useEffect, useState } from "react";
import { Radio, Square, XCircle } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { useAppStore } from "@/stores/appStore";
import { SPRING, motionTransition, prefersReducedMotion } from "@/components/ui";

const STATE_LABEL: Record<string, string> = {
  pairing: "配对中",
  starting: "启动中",
  streaming: "串流中",
  ending: "断开中",
};

function elapsed(startedAt: string | null, now: number): string {
  if (!startedAt) return "00:00";
  const startMs = new Date(startedAt).getTime();
  const sec = Math.max(0, Math.floor((now - startMs) / 1000));
  return `${String(Math.floor(sec / 60)).padStart(2, "0")}:${String(sec % 60).padStart(2, "0")}`;
}

/**
 * 会话状态胶囊（Dynamic Island 风格）。
 * 悬浮毛玻璃胶囊而非占满顶部的横条 —— 不挤压页面布局。
 */
export function SessionBar() {
  const { session, disconnect } = useAppStore();
  const [now, setNow] = useState(() => Date.now());

  const streaming = session.state === "streaming";
  useEffect(() => {
    if (!streaming) return;
    const id = window.setInterval(() => setNow(Date.now()), 1000);
    return () => window.clearInterval(id);
  }, [streaming]);

  const visible = session.state !== "idle";
  const reduced = prefersReducedMotion();

  return (
    <div className="pointer-events-none fixed bottom-5 left-[216px] right-0 z-30 flex justify-center px-4">
      <AnimatePresence>
        {visible && (
          <motion.div
            key="island"
            initial={reduced ? { opacity: 0 } : { opacity: 0, y: 14, scale: 0.94 }}
            animate={reduced ? { opacity: 1 } : { opacity: 1, y: 0, scale: 1 }}
            exit={reduced ? { opacity: 0 } : { opacity: 0, y: 14, scale: 0.94 }}
            transition={motionTransition(SPRING)}
            className="material-island pointer-events-auto flex items-center gap-2.5 rounded-pill px-3.5 py-2"
          >
            <span className="h-2 w-2 animate-pulse rounded-full bg-system-green" />
            <Radio className="h-3.5 w-3.5 text-brand-600" strokeWidth={2} />
            <span className="text-body font-medium text-ink-900">
              {STATE_LABEL[session.state] ?? session.state}
            </span>
            <span className="font-mono text-body text-ink-500 tabular-nums">
              {session.host_name ?? session.host_ip}
            </span>
            {streaming && (
              <span className="font-mono text-caption text-ink-400 tabular-nums">
                {elapsed(session.started_at, now)}
                {session.connect_ms != null ? ` · ${session.connect_ms}ms` : ""}
              </span>
            )}

            <span className="ml-1 flex items-center gap-1">
              <button
                type="button"
                onClick={() => disconnect(false)}
                title="断开画面"
                className="press flex h-7 items-center gap-1 rounded-pill bg-black/[0.05] px-2.5 text-caption font-medium text-ink-700 hover:bg-black/[0.09]"
              >
                <Square className="h-2.5 w-2.5" strokeWidth={2.25} />
                断开
              </button>
              <button
                type="button"
                onClick={() => disconnect(true)}
                title="结束远程应用"
                className="press flex h-7 items-center gap-1 rounded-pill bg-system-red/12 px-2.5 text-caption font-medium text-system-red hover:bg-system-red/20"
              >
                <XCircle className="h-3 w-3" strokeWidth={2} />
                结束
              </button>
            </span>
          </motion.div>
        )}
      </AnimatePresence>
    </div>
  );
}
