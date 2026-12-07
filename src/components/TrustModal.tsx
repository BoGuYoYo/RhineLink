import { ShieldCheck } from "lucide-react";
import { useAppStore } from "@/stores/appStore";
import { SheetModal, SpringButton } from "@/components/ui";

/**
 * 极简安全确认卡。
 * 只留决策所需的三个事实：谁、从哪、核对码。解释性长句全部移除。
 */
export function TrustModal() {
  const { pendingTrusts, respondTrust } = useAppStore();
  const req = pendingTrusts[0];

  return (
    <SheetModal
      open={Boolean(req)}
      onClose={() => req && respondTrust(req.request_id, false)}
      title="允许设备连接？"
      footer={
        <>
          <SpringButton
            variant="secondary"
            onClick={() => req && respondTrust(req.request_id, false)}
          >
            拒绝
          </SpringButton>
          <SpringButton
            variant="primary"
            onClick={() => req && respondTrust(req.request_id, true)}
          >
            信任
          </SpringButton>
        </>
      }
    >
      {req && (
        <div className="space-y-4">
          <div className="flex items-center gap-3">
            <span className="flex h-10 w-10 shrink-0 items-center justify-center rounded-xl bg-brand-50 text-brand-600">
              <ShieldCheck className="h-5 w-5" strokeWidth={2} />
            </span>
            <div className="min-w-0">
              <p className="truncate text-body font-medium text-ink-900">
                {req.client_name}
              </p>
              <p className="truncate font-mono text-caption text-ink-500 tabular-nums">
                {req.remote_ip}
              </p>
            </div>
          </div>

          <div className="rounded-group bg-chrome-100 py-5 text-center">
            <p className="text-caption text-ink-500">核对码</p>
            <p className="mt-1 font-mono text-[34px] font-semibold leading-none tracking-[0.28em] text-ink-900 tabular-nums">
              {req.verification_code}
            </p>
          </div>

          <p className="text-center text-caption text-ink-400">
            与对方屏幕上的 6 位数字一致即可信任
          </p>
        </div>
      )}
    </SheetModal>
  );
}
