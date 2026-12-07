import { useEffect, useState } from "react";
import { Download, Plus, Trash2, Upload } from "lucide-react";
import type {
  AudioConfig,
  CaptureSystemKeys,
  DisplayMode,
  Profile,
  VideoCodec,
} from "@/api/tauri";
import { useAppStore } from "@/stores/appStore";
import {
  InsetGroup,
  PageHeader,
  Pill,
  SegmentedControl,
  SettingRow,
  SpringButton,
  Switch,
  type SegmentOption,
} from "@/components/ui";

function isValidProfileCandidate(item: unknown): item is Profile {
  if (!item || typeof item !== "object") return false;
  const p = item as Record<string, unknown>;
  return (
    typeof p.id === "string" &&
    p.id.trim().length > 0 &&
    typeof p.name === "string" &&
    p.name.trim().length > 0 &&
    typeof p.resolution === "string" &&
    typeof p.fps === "number" &&
    typeof p.bitrate_kbps === "number" &&
    typeof p.host_app === "string"
  );
}

const DISPLAY_MODES: ReadonlyArray<SegmentOption<DisplayMode>> = [
  { value: "borderless", label: "无边框" },
  { value: "fullscreen", label: "全屏" },
  { value: "windowed", label: "窗口" },
];

const CAPTURE_KEYS: ReadonlyArray<SegmentOption<CaptureSystemKeys>> = [
  { value: "never", label: "从不" },
  { value: "fullscreen", label: "全屏时" },
  { value: "always", label: "始终" },
];

const AUDIO: ReadonlyArray<SegmentOption<AudioConfig>> = [
  { value: "stereo", label: "立体声" },
  { value: "5.1-surround", label: "5.1" },
  { value: "7.1-surround", label: "7.1" },
];

const CODECS: ReadonlyArray<SegmentOption<VideoCodec>> = [
  { value: "HEVC", label: "HEVC" },
  { value: "H.264", label: "H.264" },
  { value: "AV1", label: "AV1" },
  { value: "auto", label: "自动" },
];

const TOGGLES: Array<[keyof Profile, string]> = [
  ["yuv444", "文字清晰"],
  ["vsync", "垂直同步"],
  ["frame_pacing", "帧节奏平滑"],
  ["absolute_mouse", "绝对鼠标"],
  ["multi_controller", "多手柄"],
  ["background_gamepad", "后台手柄"],
  ["performance_overlay", "性能浮层"],
  ["quit_after", "退出时关闭应用"],
  ["keep_awake", "防休眠"],
];

export function Profiles() {
  const { config, saveProfile, deleteProfile, pushToast } = useAppStore();
  const profiles = config?.profile ?? [];
  const [selectedId, setSelectedId] = useState<string>(profiles[0]?.id ?? "office");
  const [isNewDraft, setIsNewDraft] = useState(false);
  const current = profiles.find((p) => p.id === selectedId) ?? profiles[0];
  const [draft, setDraft] = useState<Profile | null>(current ?? null);

  useEffect(() => {
    if (isNewDraft) return;
    if (profiles.length === 0) {
      setDraft(null);
      return;
    }
    const match = profiles.find((p) => p.id === selectedId) ?? profiles[0];
    setSelectedId(match.id);
    setDraft({ ...match });
  }, [profiles, selectedId, isNewDraft]);

  const selectProfile = (p: Profile) => {
    setIsNewDraft(false);
    setSelectedId(p.id);
    setDraft({ ...p });
  };

  const handleCreateCustom = () => {
    const id = `custom-${Date.now().toString(36)}`;
    setIsNewDraft(true);
    setSelectedId(id);
    setDraft({
      id,
      name: "自定义场景",
      description: "",
      builtin: false,
      resolution: "1920x1080",
      fps: 60,
      bitrate_kbps: 25_000,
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
      host_app: "RL·Desktop",
      host_actions: ["keep_awake"],
    });
  };

  const handleSaveDraft = async () => {
    if (!activeDraft) return;
    if (await saveProfile(activeDraft)) {
      setIsNewDraft(false);
      setSelectedId(activeDraft.id);
    }
  };

  const handleDeleteDraft = async (id: string) => {
    if (isNewDraft) {
      setIsNewDraft(false);
      const first = profiles[0];
      if (first) {
        setSelectedId(first.id);
        setDraft({ ...first });
      }
      return;
    }
    if (await deleteProfile(id)) {
      const remaining = profiles.filter((p) => p.id !== id);
      if (remaining[0]) {
        setSelectedId(remaining[0].id);
        setDraft({ ...remaining[0] });
      }
    }
  };

  const handleExportJson = () => {
    const blob = new Blob([JSON.stringify(profiles, null, 2)], {
      type: "application/json",
    });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = "rhinelink-profiles.json";
    a.click();
    URL.revokeObjectURL(url);
  };

  const handleImportJson = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const input = e.target;
    const file = input.files?.[0];
    if (!file) return;
    try {
      const parsed: unknown = JSON.parse(await file.text());
      if (!Array.isArray(parsed) || parsed.length === 0) {
        pushToast("error", "导入失败: 需要非空预设数组");
        return;
      }
      const valid = parsed.filter(isValidProfileCandidate);
      if (valid.length === 0) {
        pushToast("error", "导入失败: 未找到有效预设");
        return;
      }
      let imported = 0;
      for (const p of valid) {
        if (await saveProfile({ ...p, builtin: false })) imported++;
      }
      pushToast("success", `已导入 ${imported} 个预设`);
    } catch (err) {
      pushToast("error", String(err));
    } finally {
      input.value = "";
    }
  };

  const activeDraft = draft ?? current;

  return (
    <div className="mx-auto max-w-[880px] space-y-5">
      <PageHeader
        title="场景预设"
        actions={
          <>
            <SpringButton variant="secondary" size="sm" onClick={handleExportJson}>
              <Download className="h-3.5 w-3.5" strokeWidth={2} />
              导出
            </SpringButton>
            <label className="press inline-flex h-7 cursor-pointer items-center gap-1.5 rounded-control bg-white px-3 text-caption font-medium text-ink-900 shadow-control ring-1 ring-inset ring-black/[0.08] hover:bg-chrome-100">
              <Upload className="h-3.5 w-3.5" strokeWidth={2} />
              导入
              <input
                type="file"
                accept="application/json"
                onChange={handleImportJson}
                className="hidden"
              />
            </label>
            <SpringButton variant="primary" size="sm" onClick={handleCreateCustom}>
              <Plus className="h-3.5 w-3.5" strokeWidth={2} />
              新建
            </SpringButton>
          </>
        }
      />

      <div className="grid grid-cols-1 gap-5 md:grid-cols-12">
        <div className="space-y-1 md:col-span-4">
          {profiles.map((p) => {
            const active = !isNewDraft && activeDraft?.id === p.id;
            return (
              <button
                key={p.id}
                type="button"
                onClick={() => selectProfile(p)}
                className={`press flex w-full items-center gap-2 rounded-control px-3 py-2.5 text-left ${
                  active
                    ? "bg-white shadow-control"
                    : "text-ink-700 hover:bg-black/[0.04]"
                }`}
              >
                <span className="min-w-0 flex-1">
                  <span className="block truncate text-body font-medium text-ink-900">
                    {p.name}
                  </span>
                  <span className="block truncate font-mono text-caption text-ink-400 tabular-nums">
                    {p.resolution === "native" ? "原生" : p.resolution} · {p.fps}fps ·{" "}
                    {Math.round(p.bitrate_kbps / 1000)}M
                  </span>
                </span>
                {p.builtin && <Pill tone="neutral">内置</Pill>}
              </button>
            );
          })}
          {isNewDraft && activeDraft && (
            <button
              type="button"
              className="press flex w-full items-center gap-2 rounded-control bg-white px-3 py-2.5 text-left shadow-control"
            >
              <span className="min-w-0 flex-1">
                <span className="block truncate text-body font-medium text-ink-900">
                  {activeDraft.name || "自定义场景"}
                </span>
                <span className="block truncate font-mono text-caption text-ink-400 tabular-nums">
                  {activeDraft.resolution === "native" ? "原生" : activeDraft.resolution} ·{" "}
                  {activeDraft.fps}fps · {Math.round(activeDraft.bitrate_kbps / 1000)}M
                </span>
              </span>
              <Pill tone="brand">未保存</Pill>
            </button>
          )}
        </div>

        {activeDraft && (
          <div className="space-y-5 md:col-span-8">
            <InsetGroup title="基本">
              <SettingRow label="名称">
                <input
                  value={activeDraft.name}
                  onChange={(e) => setDraft({ ...activeDraft, name: e.target.value })}
                  className="h-8 w-44 rounded-control bg-chrome-100 px-2.5 text-body text-ink-900 focus:bg-white"
                />
              </SettingRow>
              <SettingRow label="远端应用">
                <input
                  value={activeDraft.host_app}
                  onChange={(e) => setDraft({ ...activeDraft, host_app: e.target.value })}
                  className="h-8 w-44 rounded-control bg-chrome-100 px-2.5 font-mono text-body text-ink-900 focus:bg-white"
                />
              </SettingRow>
              <SettingRow label="分辨率">
                <input
                  value={activeDraft.resolution}
                  onChange={(e) =>
                    setDraft({ ...activeDraft, resolution: e.target.value })
                  }
                  placeholder="native 或 1920x1080"
                  className="h-8 w-44 rounded-control bg-chrome-100 px-2.5 font-mono text-body text-ink-900 focus:bg-white"
                />
              </SettingRow>
              <SettingRow label="帧率" hint={`${activeDraft.fps} FPS`}>
                <input
                  type="range"
                  min={24}
                  max={240}
                  step={6}
                  value={activeDraft.fps}
                  onChange={(e) =>
                    setDraft({ ...activeDraft, fps: Number(e.target.value) })
                  }
                  className="w-36 accent-brand-600"
                />
              </SettingRow>
              <SettingRow
                label="码率"
                hint={`${Math.round(activeDraft.bitrate_kbps / 1000)} Mbps`}
              >
                <input
                  type="range"
                  min={2}
                  max={250}
                  step={1}
                  value={Math.round(activeDraft.bitrate_kbps / 1000)}
                  onChange={(e) =>
                    setDraft({
                      ...activeDraft,
                      bitrate_kbps: Number(e.target.value) * 1000,
                    })
                  }
                  className="w-36 accent-brand-600"
                />
              </SettingRow>
              <SettingRow label="编码器">
                <SegmentedControl
                  options={CODECS}
                  value={activeDraft.codec}
                  onChange={(v) => setDraft({ ...activeDraft, codec: v })}
                  size="sm"
                  ariaLabel="编码器"
                />
              </SettingRow>
              <SettingRow label="显示模式">
                <SegmentedControl
                  options={DISPLAY_MODES}
                  value={activeDraft.display_mode}
                  onChange={(v) => setDraft({ ...activeDraft, display_mode: v })}
                  size="sm"
                  ariaLabel="显示模式"
                />
              </SettingRow>
              <SettingRow label="捕获系统键">
                <SegmentedControl
                  options={CAPTURE_KEYS}
                  value={activeDraft.capture_system_keys}
                  onChange={(v) => setDraft({ ...activeDraft, capture_system_keys: v })}
                  size="sm"
                  ariaLabel="捕获系统键"
                />
              </SettingRow>
              <SettingRow label="音频">
                <SegmentedControl
                  options={AUDIO}
                  value={activeDraft.audio_config}
                  onChange={(v) => setDraft({ ...activeDraft, audio_config: v })}
                  size="sm"
                  ariaLabel="音频"
                />
              </SettingRow>
            </InsetGroup>

            <InsetGroup title="体验">
              {TOGGLES.map(([field, label]) => (
                <SettingRow key={field} label={label}>
                  <Switch
                    checked={Boolean(activeDraft[field])}
                    onChange={(v) => setDraft({ ...activeDraft, [field]: v })}
                  />
                </SettingRow>
              ))}
            </InsetGroup>

            <div className="flex items-center justify-between">
              {!activeDraft.builtin ? (
                <SpringButton
                  variant="ghost"
                  onClick={() => handleDeleteDraft(activeDraft.id)}
                  className="text-system-red"
                >
                  <Trash2 className="h-3.5 w-3.5" strokeWidth={2} />
                  {isNewDraft ? "放弃" : "删除"}
                </SpringButton>
              ) : (
                <span className="text-caption text-ink-400">内置预设可改不可删</span>
              )}
              <SpringButton variant="primary" onClick={handleSaveDraft}>
                保存
              </SpringButton>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
