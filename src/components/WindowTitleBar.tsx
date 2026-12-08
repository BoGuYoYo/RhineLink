import { useEffect, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { Copy, Minus, Square, X } from "lucide-react";
import { isTauriRuntime } from "@/api/tauri";

/**
 * 无边框浅色窗口顶部无缝拖拽条 + 极简窗口控制键。
 * 与浅灰画布 (#F5F5F7) 融为一体，彻底消除深色系统原生标题栏黑边。
 */
export function WindowTitleBar() {
  const [maximized, setMaximized] = useState(false);

  useEffect(() => {
    if (!isTauriRuntime()) return;
    const win = getCurrentWindow();
    let cancelled = false;

    const sync = () => {
      win
        .isMaximized()
        .then((v) => {
          if (!cancelled) setMaximized(v);
        })
        .catch(() => {});
    };

    sync();
    const unlistenPromise = win.onResized(() => sync());
    return () => {
      cancelled = true;
      unlistenPromise.then((fn) => fn()).catch(() => {});
    };
  }, []);

  const handleMinimize = () => {
    if (!isTauriRuntime()) return;
    getCurrentWindow().minimize().catch(() => {});
  };

  const handleToggleMaximize = () => {
    if (!isTauriRuntime()) return;
    getCurrentWindow()
      .toggleMaximize()
      .then(() => getCurrentWindow().isMaximized())
      .then(setMaximized)
      .catch(() => {});
  };

  const handleClose = () => {
    if (!isTauriRuntime()) return;
    getCurrentWindow().close().catch(() => {});
  };

  return (
    <div className="flex h-9 shrink-0 select-none items-center justify-end bg-transparent">
      {/* 透明拖拽区：单击拖动窗口，双击最大化/还原 */}
      <div
        data-tauri-drag-region
        onDoubleClick={handleToggleMaximize}
        className="h-full flex-1"
      />

      {/* 极简浅色窗口控制键 */}
      <div className="flex h-full shrink-0 items-center">
        <button
          type="button"
          onClick={handleMinimize}
          aria-label="最小化"
          title="最小化"
          className="flex h-9 w-11 items-center justify-center text-ink-500 transition-colors hover:bg-black/[0.06] hover:text-ink-900 active:bg-black/[0.1]"
        >
          <Minus className="h-3.5 w-3.5" strokeWidth={1.75} />
        </button>
        <button
          type="button"
          onClick={handleToggleMaximize}
          aria-label={maximized ? "还原" : "最大化"}
          title={maximized ? "还原" : "最大化"}
          className="flex h-9 w-11 items-center justify-center text-ink-500 transition-colors hover:bg-black/[0.06] hover:text-ink-900 active:bg-black/[0.1]"
        >
          {maximized ? (
            <Copy className="h-3 w-3 -scale-x-100" strokeWidth={1.75} />
          ) : (
            <Square className="h-3 w-3" strokeWidth={1.75} />
          )}
        </button>
        <button
          type="button"
          onClick={handleClose}
          aria-label="隐藏到托盘"
          title="隐藏到托盘"
          className="flex h-9 w-11 items-center justify-center text-ink-500 transition-colors hover:bg-system-red hover:text-white active:brightness-95"
        >
          <X className="h-4 w-4" strokeWidth={1.75} />
        </button>
      </div>
    </div>
  );
}
