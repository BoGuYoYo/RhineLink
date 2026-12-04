import { ShieldCheck, X } from "lucide-react";
import { useAppStore } from "@/stores/appStore";

export function TrustModal() {
  const { pendingTrusts, respondTrust } = useAppStore();
  if (pendingTrusts.length === 0) return null;

  const req = pendingTrusts[0];

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center bg-black/70 p-4 backdrop-blur-sm">
      <div className="w-full max-w-md rounded-xl border border-rhine-amber/40 bg-obsidian-900 p-6 shadow-2xl">
        <div className="flex items-start justify-between">
          <div className="flex items-center gap-2.5">
            <ShieldCheck className="h-6 w-6 text-rhine-amber" />
            <div>
              <h3 className="text-base font-semibold text-slate-100">
                新的控制端互信请求
              </h3>
              <p className="text-xs text-slate-400">
                请核对双方屏幕显示的 6 位安全码一致后再批准
              </p>
            </div>
          </div>
          <button
            type="button"
            onClick={() => respondTrust(req.request_id, false)}
            className="text-slate-400 hover:text-slate-200"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        <div className="mt-5 space-y-2 rounded-lg border border-obsidian-700 bg-obsidian-950 p-4 text-xs">
          <div className="flex justify-between">
            <span className="text-slate-400">客户端主机名</span>
            <span className="font-medium text-slate-100">{req.client_name}</span>
          </div>
          <div className="flex justify-between">
            <span className="text-slate-400">Tailscale 来源 IP</span>
            <span className="font-mono text-rhine-cyan">{req.remote_ip}</span>
          </div>
          <div className="flex justify-between">
            <span className="text-slate-400">Ed25519 Key ID</span>
            <span className="font-mono text-slate-300">{req.key_id}</span>
          </div>
          <div className="flex justify-between">
            <span className="text-slate-400">请求编号 (5 分钟有效)</span>
            <span className="font-mono text-[11px] text-slate-400">
              {req.request_id.slice(0, 12)}…
            </span>
          </div>
        </div>

        <div className="mt-4 rounded-lg border border-rhine-amber/30 bg-rhine-amber/5 py-4 text-center">
          <div className="text-[11px] uppercase tracking-widest text-rhine-gold/80">
            6 位安全核对码 (SAS)
          </div>
          <div className="mt-1 font-mono text-3xl font-bold tracking-[0.35em] text-rhine-gold">
            {req.verification_code}
          </div>
        </div>

        <div className="mt-5 flex justify-end gap-2.5">
          <button
            type="button"
            onClick={() => respondTrust(req.request_id, false)}
            className="rounded-lg border border-obsidian-600 bg-obsidian-800 px-4 py-2 text-xs font-medium text-slate-300 hover:bg-obsidian-700"
          >
            拒绝
          </button>
          <button
            type="button"
            onClick={() => respondTrust(req.request_id, true)}
            className="rounded-lg bg-rhine-amber px-4 py-2 text-xs font-semibold text-obsidian-950 hover:bg-rhine-gold"
          >
            确认一致并信任该设备
          </button>
        </div>
      </div>
    </div>
  );
}
