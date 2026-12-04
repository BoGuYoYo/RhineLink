import { ShieldCheck, X } from "lucide-react";
import { useAppStore } from "@/stores/appStore";

export function TrustModal() {
  const { pendingTrusts, respondTrust } = useAppStore();
  if (pendingTrusts.length === 0) return null;

  const req = pendingTrusts[0];

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-ink-900/35 p-4 backdrop-blur-[2px]">
      <div className="w-full max-w-md rounded-2xl border border-chrome-200 bg-white p-6 shadow-popover">
        <div className="flex items-start justify-between gap-3">
          <div className="flex items-center gap-3">
            <div className="flex h-10 w-10 shrink-0 items-center justify-center rounded-xl bg-brand-50 text-brand-600">
              <ShieldCheck className="h-5 w-5" strokeWidth={1.75} />
            </div>
            <div>
              <h3 className="text-base font-semibold text-ink-900">
                新的控制端互信请求
              </h3>
              <p className="mt-0.5 text-xs text-ink-500">
                请核对双方屏幕显示的 6 位安全码一致后再批准
              </p>
            </div>
          </div>
          <button
            type="button"
            onClick={() => respondTrust(req.request_id, false)}
            className="rounded-lg p-1 text-ink-400 transition hover:bg-chrome-100 hover:text-ink-700"
            aria-label="关闭互信弹窗"
          >
            <X className="h-4 w-4" strokeWidth={1.75} />
          </button>
        </div>

        <div className="mt-5 space-y-2.5 rounded-xl border border-chrome-200 bg-chrome-50 p-4 text-xs">
          <div className="flex justify-between gap-3">
            <span className="text-ink-500">客户端主机名</span>
            <span className="font-semibold text-ink-900">{req.client_name}</span>
          </div>
          <div className="flex justify-between gap-3">
            <span className="text-ink-500">Tailscale 来源 IP</span>
            <span className="font-mono font-medium text-brand-600">
              {req.remote_ip}
            </span>
          </div>
          <div className="flex justify-between gap-3">
            <span className="text-ink-500">Ed25519 Key ID</span>
            <span className="font-mono text-ink-700">{req.key_id}</span>
          </div>
          <div className="flex justify-between gap-3">
            <span className="text-ink-500">请求编号 (5 分钟有效)</span>
            <span className="font-mono text-[11px] text-ink-500">
              {req.request_id.slice(0, 12)}...
            </span>
          </div>
        </div>

        <div className="mt-4 rounded-xl border border-brand-100 bg-brand-50/70 py-4 text-center">
          <div className="text-[11px] font-medium uppercase tracking-widest text-brand-700">
            6 位安全核对码 (SAS)
          </div>
          <div className="mt-1 font-mono text-3xl font-bold tracking-[0.35em] text-brand-600">
            {req.verification_code}
          </div>
        </div>

        <div className="mt-5 flex justify-end gap-2.5">
          <button
            type="button"
            onClick={() => respondTrust(req.request_id, false)}
            className="rounded-xl border border-chrome-300 bg-white px-4 py-2 text-xs font-medium text-ink-700 transition hover:bg-chrome-100"
          >
            拒绝
          </button>
          <button
            type="button"
            onClick={() => respondTrust(req.request_id, true)}
            className="rounded-xl bg-brand-600 px-4 py-2 text-xs font-semibold text-white transition hover:bg-brand-700"
          >
            确认一致并信任该设备
          </button>
        </div>
      </div>
    </div>
  );
}
