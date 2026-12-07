import { SheetModal, SpringButton } from "@/components/ui";

export interface TrustDialogState {
  hostIp: string;
  hostName: string;
  code: string;
  pendingProfileId?: string;
}

interface Props {
  state: TrustDialogState | null;
  onClose: () => void;
  onCheck: () => void;
}

/** 等待对方批准互信。核对码是唯一需要用户核对的事实。 */
export function TrustSheet({ state, onClose, onCheck }: Props) {
  return (
    <SheetModal
      open={Boolean(state)}
      onClose={onClose}
      title={state ? `等待 ${state.hostName} 确认` : "等待确认"}
      footer={
        <>
          <SpringButton variant="secondary" onClick={onClose}>
            关闭
          </SpringButton>
          <SpringButton variant="primary" onClick={onCheck}>
            检查状态
          </SpringButton>
        </>
      }
    >
      {state && (
        <div className="space-y-4">
          <div className="rounded-group bg-chrome-100 py-5 text-center">
            <p className="text-caption text-ink-500">核对码</p>
            <p className="mt-1 font-mono text-[34px] font-semibold leading-none tracking-[0.28em] text-ink-900 tabular-nums">
              {state.code}
            </p>
          </div>
          <p className="text-center text-caption text-ink-400">
            对方批准后自动继续
          </p>
        </div>
      )}
    </SheetModal>
  );
}
