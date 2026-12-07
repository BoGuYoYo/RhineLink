import { useEffect, useState } from "react";
import { SheetModal, SpringButton, InsetGroup, SettingRow } from "@/components/ui";

export interface WolDraft {
  name: string;
  ts_ip: string;
  mac: string;
  wol_relay: string;
}

interface Props {
  draft: WolDraft | null;
  onClose: () => void;
  onSubmit: (draft: WolDraft) => void;
}

/** 远程唤醒。魔术包无法跨三层路由这一事实只在失败时才需要说，字段本身已足够直白。 */
export function WolSheet({ draft, onClose, onSubmit }: Props) {
  const [local, setLocal] = useState<WolDraft | null>(draft);

  // 每次打开（包括同一设备取消后重新打开）都重新同步为最新的 draft，关闭期间保留上次值供退场动画使用
  useEffect(() => {
    if (draft) setLocal({ ...draft });
  }, [draft]);

  const current = local ?? draft;

  return (
    <SheetModal
      open={Boolean(draft)}
      onClose={onClose}
      title={current ? `唤醒 ${current.name}` : "远程唤醒"}
      footer={
        <>
          <SpringButton variant="secondary" onClick={onClose}>
            取消
          </SpringButton>
          <SpringButton
            variant="primary"
            disabled={!current}
            onClick={() => current && onSubmit(current)}
          >
            唤醒
          </SpringButton>
        </>
      }
    >
      {current && (
        <InsetGroup footer="跨网段唤醒需填写同局域网的常开设备 IP。">
          <SettingRow label="MAC 地址">
            <input
              value={current.mac}
              onChange={(e) => setLocal({ ...current, mac: e.target.value })}
              placeholder="AA:BB:CC:DD:EE:FF"
              className="h-8 w-48 rounded-control bg-chrome-100 px-2.5 font-mono text-body text-ink-900 placeholder:text-ink-300 focus:bg-white tabular-nums"
            />
          </SettingRow>
          <SettingRow label="唤醒中继" hint="留空则本机直发">
            <input
              value={current.wol_relay}
              onChange={(e) => setLocal({ ...current, wol_relay: e.target.value })}
              placeholder="100.x.y.z"
              className="h-8 w-48 rounded-control bg-chrome-100 px-2.5 font-mono text-body text-ink-900 placeholder:text-ink-300 focus:bg-white tabular-nums"
            />
          </SettingRow>
        </InsetGroup>
      )}
    </SheetModal>
  );
}
