import { KeyRound, ShieldCheck } from "lucide-react";
import { SheetModal, SpringButton } from "@/components/ui";
import type { TsPeer } from "@/api/tauri";

export interface PairWizardState {
  peer: TsPeer;
  profileId: string;
  reason: string;
  kind: "trust_or_pair" | "host_unready" | "manual_only";
  manualPin: string | null;
  manualState: "idle" | "waiting" | "paired" | "failed";
  manualMessage: string;
}

interface Props {
  state: PairWizardState | null;
  onClose: () => void;
  onRequestTrust: (peer: TsPeer, profileId: string) => void;
  onStartPin: (peer: TsPeer, profileId: string) => void;
}

/**
 * 首次连接的一次性配对。
 * 只呈现两条路径（互信 / PIN），不解释 Sunshine 凭据等内部概念。
 */
export function PairSheet({
  state,
  onClose,
  onRequestTrust,
  onStartPin,
}: Props) {
  const pin = state?.manualPin;

  return (
    <SheetModal
      open={Boolean(state)}
      onClose={onClose}
      title={state ? `配对 ${state.peer.hostname}` : "配对"}
      footer={
        state ? (
          <>
            {pin && state.manualState === "failed" && (
              <SpringButton
                variant="primary"
                onClick={() => onStartPin(state.peer, state.profileId)}
              >
                重新生成
              </SpringButton>
            )}
            <SpringButton variant="secondary" onClick={onClose}>
              取消
            </SpringButton>
          </>
        ) : undefined
      }
    >
      {state && pin ? (
        <div className="space-y-4">
          <div className="rounded-group bg-chrome-100 py-5 text-center">
            <p className="text-caption text-ink-500">PIN 码</p>
            <p className="mt-1 font-mono text-[38px] font-semibold leading-none tracking-[0.3em] text-ink-900 tabular-nums">
              {pin}
            </p>
          </div>
          <p className="text-center text-body text-ink-500">
            {state.manualState === "failed"
              ? state.manualMessage
              : "在被控端打开 localhost:47990/pin 输入"}
          </p>
        </div>
      ) : state ? (
        <div className="space-y-2.5">
          {state.kind === "host_unready" && (
            <p className="rounded-control bg-system-amber/12 px-3 py-2 text-caption text-[#B26A00]">
              被控端尚未绑定 Sunshine 凭据，可用下方 PIN 一次性配对。
            </p>
          )}
          {state.kind === "trust_or_pair" && (
            <button
              type="button"
              onClick={() => onRequestTrust(state.peer, state.profileId)}
              className="press flex w-full items-center gap-3 rounded-group bg-white p-3.5 text-left shadow-card hover:bg-chrome-100/60"
            >
              <span className="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-brand-50 text-brand-600">
                <KeyRound className="h-4 w-4" strokeWidth={2} />
              </span>
              <span className="min-w-0 flex-1">
                <span className="block text-body font-medium text-ink-900">
                  双机互信
                </span>
                <span className="block truncate text-caption text-ink-500">
                  后续免 PIN，解锁剪贴板与传文件
                </span>
              </span>
            </button>
          )}

          <button
            type="button"
            onClick={() => onStartPin(state.peer, state.profileId)}
            className="press flex w-full items-center gap-3 rounded-group bg-white p-3.5 text-left shadow-card hover:bg-chrome-100/60"
          >
            <span className="flex h-9 w-9 shrink-0 items-center justify-center rounded-xl bg-chrome-200 text-ink-700">
              <ShieldCheck className="h-4 w-4" strokeWidth={2} />
            </span>
            <span className="min-w-0 flex-1">
              <span className="block text-body font-medium text-ink-900">
                4 位 PIN 配对
              </span>
              <span className="block truncate text-caption text-ink-500">
                一次性，无需改被控端密码
              </span>
            </span>
          </button>
        </div>
      ) : null}
    </SheetModal>
  );
}
