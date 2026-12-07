import { useEffect, useState } from "react";
import { SheetModal, SpringButton, InsetGroup, SettingRow } from "@/components/ui";
import type { Profile } from "@/api/tauri";

export interface QuickDraft {
  name: string;
  host_app: string;
  resolution: string;
  fps: number;
  bitrateMbps: number;
}

interface Props {
  open: boolean;
  onClose: () => void;
  onSubmit: (profile: Profile) => Promise<boolean> | boolean;
}

const DEFAULT: QuickDraft = {
  name: "",
  host_app: "RL·Desktop",
  resolution: "1920x1080",
  fps: 60,
  bitrateMbps: 25,
};

const RESOLUTIONS = [
  { value: "native", label: "原生" },
  { value: "1280x720", label: "720p" },
  { value: "1920x1080", label: "1080p" },
  { value: "2560x1440", label: "2K" },
  { value: "3840x2160", label: "4K" },
];

/** 添加快速启动项。码率用 Mbps，仅在保存成功或关闭后重置表单。 */
export function QuickLaunchSheet({ open, onClose, onSubmit }: Props) {
  const [draft, setDraft] = useState<QuickDraft>(DEFAULT);

  useEffect(() => {
    if (!open) setDraft(DEFAULT);
  }, [open]);

  const submit = async () => {
    const ok = await onSubmit({
      id: `quick-${Date.now().toString(36)}`,
      name: draft.name.trim(),
      description: `快速启动 ${draft.host_app}`,
      builtin: false,
      resolution: draft.resolution,
      fps: draft.fps,
      bitrate_kbps: draft.bitrateMbps * 1000,
      codec: "HEVC",
      yuv444: false,
      vsync: true,
      frame_pacing: true,
      absolute_mouse: false,
      display_mode: "borderless",
      capture_system_keys: "fullscreen",
      audio_config: "stereo",
      multi_controller: true,
      background_gamepad: false,
      performance_overlay: false,
      quit_after: false,
      keep_awake: true,
      host_app: draft.host_app.trim(),
      host_actions: ["keep_awake"],
    });
    if (ok) setDraft(DEFAULT);
  };

  return (
    <SheetModal
      open={open}
      onClose={onClose}
      title="添加启动项"
      footer={
        <>
          <SpringButton variant="secondary" onClick={onClose}>
            取消
          </SpringButton>
          <SpringButton variant="primary" onClick={submit}>
            添加
          </SpringButton>
        </>
      }
    >
      <InsetGroup>
        <SettingRow label="名称">
          <input
            value={draft.name}
            onChange={(e) => setDraft({ ...draft, name: e.target.value })}
            placeholder="Steam 大屏"
            className="h-8 w-44 rounded-control bg-chrome-100 px-2.5 text-body text-ink-900 placeholder:text-ink-300 focus:bg-white"
          />
        </SettingRow>
        <SettingRow label="远端应用">
          <input
            value={draft.host_app}
            onChange={(e) => setDraft({ ...draft, host_app: e.target.value })}
            placeholder="RL·Steam"
            className="h-8 w-44 rounded-control bg-chrome-100 px-2.5 font-mono text-body text-ink-900 placeholder:text-ink-300 focus:bg-white"
          />
        </SettingRow>
        <SettingRow label="分辨率">
          <select
            value={draft.resolution}
            onChange={(e) => setDraft({ ...draft, resolution: e.target.value })}
            className="h-8 rounded-control bg-chrome-100 px-2 text-body text-ink-900 focus:bg-white"
          >
            {RESOLUTIONS.map((r) => (
              <option key={r.value} value={r.value}>
                {r.label}
              </option>
            ))}
          </select>
        </SettingRow>
        <SettingRow label="帧率">
          <input
            type="number"
            min={30}
            max={240}
            value={draft.fps}
            onChange={(e) =>
              setDraft({ ...draft, fps: Number(e.target.value) || 60 })
            }
            className="h-8 w-20 rounded-control bg-chrome-100 px-2 font-mono text-body text-ink-900 tabular-nums focus:bg-white"
          />
        </SettingRow>
        <SettingRow label="码率" hint="Mbps">
          <input
            type="number"
            min={4}
            max={150}
            value={draft.bitrateMbps}
            onChange={(e) =>
              setDraft({ ...draft, bitrateMbps: Number(e.target.value) || 25 })
            }
            className="h-8 w-20 rounded-control bg-chrome-100 px-2 font-mono text-body text-ink-900 tabular-nums focus:bg-white"
          />
        </SettingRow>
      </InsetGroup>
    </SheetModal>
  );
}
