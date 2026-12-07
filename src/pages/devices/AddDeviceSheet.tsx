import { useEffect, useState } from "react";
import { SheetModal, SpringButton, InsetGroup, SettingRow } from "@/components/ui";

export interface ManualDeviceDraft {
  name: string;
  ip: string;
  mac: string;
}

interface Props {
  open: boolean;
  onClose: () => void;
  onSubmit: (draft: ManualDeviceDraft) => Promise<boolean> | boolean;
}

const EMPTY_DRAFT: ManualDeviceDraft = { name: "", ip: "", mac: "" };

/** 手动添加直连设备。仅在保存成功或关闭后重置表单，校验失败时保留已填内容。 */
export function AddDeviceSheet({ open, onClose, onSubmit }: Props) {
  const [draft, setDraft] = useState<ManualDeviceDraft>(EMPTY_DRAFT);

  useEffect(() => {
    if (!open) setDraft(EMPTY_DRAFT);
  }, [open]);

  const submit = async () => {
    const ok = await onSubmit(draft);
    if (ok) setDraft(EMPTY_DRAFT);
  };

  return (
    <SheetModal
      open={open}
      onClose={onClose}
      title="添加设备"
      footer={
        <>
          <SpringButton variant="secondary" onClick={onClose}>
            取消
          </SpringButton>
          <SpringButton variant="primary" onClick={submit}>
            保存
          </SpringButton>
        </>
      }
    >
      <InsetGroup>
        <SettingRow label="名称">
          <input
            value={draft.name}
            onChange={(e) => setDraft({ ...draft, name: e.target.value })}
            placeholder="家里游戏主机"
            className="h-8 w-48 rounded-control bg-chrome-100 px-2.5 text-body text-ink-900 placeholder:text-ink-300 focus:bg-white"
          />
        </SettingRow>
        <SettingRow label="IP 地址">
          <input
            value={draft.ip}
            onChange={(e) => setDraft({ ...draft, ip: e.target.value })}
            placeholder="192.168.1.50"
            className="h-8 w-48 rounded-control bg-chrome-100 px-2.5 font-mono text-body text-ink-900 placeholder:text-ink-300 focus:bg-white tabular-nums"
          />
        </SettingRow>
        <SettingRow label="MAC" hint="用于远程唤醒">
          <input
            value={draft.mac}
            onChange={(e) => setDraft({ ...draft, mac: e.target.value })}
            placeholder="AA:BB:CC:DD:EE:FF"
            className="h-8 w-48 rounded-control bg-chrome-100 px-2.5 font-mono text-body text-ink-900 placeholder:text-ink-300 focus:bg-white tabular-nums"
          />
        </SettingRow>
      </InsetGroup>
    </SheetModal>
  );
}
