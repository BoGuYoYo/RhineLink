import { useEffect, useState } from "react";
import { Download, Plus, Save, Trash2, Upload } from "lucide-react";
import type {
  AudioConfig,
  CaptureSystemKeys,
  DisplayMode,
  Profile,
  VideoCodec,
} from "@/api/tauri";
import { useAppStore } from "@/stores/appStore";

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

export function Profiles() {
  const { config, saveProfile, deleteProfile, pushToast } = useAppStore();
  const profiles = config?.profile ?? [];
  const [selectedId, setSelectedId] = useState<string>(
    profiles[0]?.id ?? "office"
  );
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
    const next: Profile = {
      id,
      name: "自定义场景",
      description: "新建的自定义串流配置",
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
    };
    setIsNewDraft(true);
    setSelectedId(id);
    setDraft(next);
  };

  const handleSaveDraft = async () => {
    if (!activeDraft) return;
    const ok = await saveProfile(activeDraft);
    if (ok) {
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
    const ok = await deleteProfile(id);
    if (ok) {
      setIsNewDraft(false);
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
      const text = await file.text();
      const parsed: unknown = JSON.parse(text);
      if (!Array.isArray(parsed) || parsed.length === 0) {
        pushToast("error", "导入失败: JSON 必须是非空预设数组");
        return;
      }
      const valid = parsed.filter(isValidProfileCandidate);
      if (valid.length === 0) {
        pushToast("error", "导入失败: 未找到有效预设字段");
        return;
      }
      let imported = 0;
      for (const p of valid) {
        const ok = await saveProfile({ ...p, builtin: false });
        if (ok) imported++;
      }
      pushToast("success", `已导入 ${imported} 个场景预设`);
    } catch (err) {
      pushToast("error", `导入失败: ${String(err)}`);
    } finally {
      input.value = "";
    }
  };

  const activeDraft = draft ?? current;

  return (
    <div className="mx-auto max-w-5xl space-y-6">
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div>
          <h1 className="text-[20px] font-bold tracking-tight text-ink-900">
            场景预设管理
          </h1>
          <p className="mt-0.5 text-xs text-ink-500">
            管理办公清晰 (YUV 4:4:4)、游戏高刷、弱网流畅及自定义快速启动预设
          </p>
        </div>

        <div className="flex items-center gap-2">
          <button
            type="button"
            onClick={handleCreateCustom}
            className="inline-flex items-center gap-1.5 rounded-xl bg-brand-600 px-3.5 py-2 text-xs font-semibold text-white transition hover:bg-brand-700"
          >
            <Plus className="h-3.5 w-3.5" strokeWidth={1.75} />
            新建预设
          </button>
          <button
            type="button"
            onClick={handleExportJson}
            className="inline-flex items-center gap-1.5 rounded-xl border border-chrome-300 bg-white px-3 py-2 text-xs font-medium text-ink-700 transition hover:bg-chrome-100"
          >
            <Download className="h-3.5 w-3.5" strokeWidth={1.75} />
            导出
          </button>
          <label className="inline-flex cursor-pointer items-center gap-1.5 rounded-xl border border-chrome-300 bg-white px-3 py-2 text-xs font-medium text-ink-700 transition hover:bg-chrome-100">
            <Upload className="h-3.5 w-3.5" strokeWidth={1.75} />
            导入
            <input
              type="file"
              accept="application/json"
              onChange={handleImportJson}
              className="hidden"
            />
          </label>
        </div>
      </div>

      <div className="grid grid-cols-1 gap-5 lg:grid-cols-12">
        {/* Preset selector list */}
        <div className="space-y-2 lg:col-span-4">
          {profiles.map((p) => {
            const active = activeDraft?.id === p.id;
            return (
              <button
                key={p.id}
                type="button"
                onClick={() => selectProfile(p)}
                className={`w-full rounded-2xl border p-4 text-left transition ${
                  active
                    ? "border-brand-500 bg-brand-50/60 shadow-card"
                    : "border-chrome-200 bg-white hover:border-chrome-300"
                }`}
              >
                <div className="flex items-center justify-between gap-2">
                  <span className="text-sm font-semibold text-ink-900">
                    {p.name}
                  </span>
                  {p.builtin && (
                    <span className="rounded-full bg-chrome-100 px-2 py-0.5 text-[10px] font-medium text-ink-500">
                      内置
                    </span>
                  )}
                </div>
                <div className="mt-1 font-mono text-[11px] font-medium text-brand-600">
                  {p.resolution} · {p.fps}fps · {Math.round(p.bitrate_kbps / 1000)}
                  Mbps · {p.codec}
                </div>
                <div className="mt-1 line-clamp-2 text-xs text-ink-500">
                  {p.description}
                </div>
              </button>
            );
          })}
        </div>

        {/* Editor form */}
        {activeDraft && (
          <div className="rounded-2xl border border-chrome-200 bg-white p-5 shadow-card lg:col-span-8">
            <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
              <div>
                <label className="mb-1 block text-xs font-medium text-ink-700">
                  名称
                </label>
                <input
                  value={activeDraft.name}
                  onChange={(e) =>
                    setDraft({ ...activeDraft, name: e.target.value })
                  }
                  className="w-full rounded-xl border border-chrome-300 bg-chrome-50 px-3 py-2 text-xs text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
                />
              </div>
              <div>
                <label className="mb-1 block text-xs font-medium text-ink-700">
                  被控端 Sunshine 应用名
                </label>
                <input
                  value={activeDraft.host_app}
                  onChange={(e) =>
                    setDraft({ ...activeDraft, host_app: e.target.value })
                  }
                  className="w-full rounded-xl border border-chrome-300 bg-chrome-50 px-3 py-2 font-mono text-xs text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
                />
              </div>
              <div className="md:col-span-2">
                <label className="mb-1 block text-xs font-medium text-ink-700">
                  描述
                </label>
                <input
                  value={activeDraft.description}
                  onChange={(e) =>
                    setDraft({ ...activeDraft, description: e.target.value })
                  }
                  className="w-full rounded-xl border border-chrome-300 bg-chrome-50 px-3 py-2 text-xs text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
                />
              </div>
              <div>
                <label className="mb-1 block text-xs font-medium text-ink-700">
                  分辨率 (native 或 WxH)
                </label>
                <input
                  value={activeDraft.resolution}
                  onChange={(e) =>
                    setDraft({ ...activeDraft, resolution: e.target.value })
                  }
                  className="w-full rounded-xl border border-chrome-300 bg-chrome-50 px-3 py-2 font-mono text-xs text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
                />
              </div>
              <div>
                <label className="mb-1 block text-xs font-medium text-ink-700">
                  帧率 (FPS)
                </label>
                <input
                  type="number"
                  min={24}
                  max={240}
                  value={activeDraft.fps}
                  onChange={(e) =>
                    setDraft({ ...activeDraft, fps: Number(e.target.value) })
                  }
                  className="w-full rounded-xl border border-chrome-300 bg-chrome-50 px-3 py-2 font-mono text-xs text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
                />
              </div>
              <div>
                <label className="mb-1 block text-xs font-medium text-ink-700">
                  码率 (kbps，例如 20000 = 20Mbps)
                </label>
                <input
                  type="number"
                  min={2000}
                  max={250000}
                  step={1000}
                  value={activeDraft.bitrate_kbps}
                  onChange={(e) =>
                    setDraft({
                      ...activeDraft,
                      bitrate_kbps: Number(e.target.value),
                    })
                  }
                  className="w-full rounded-xl border border-chrome-300 bg-chrome-50 px-3 py-2 font-mono text-xs text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
                />
              </div>
              <div>
                <label className="mb-1 block text-xs font-medium text-ink-700">
                  编码格式
                </label>
                <select
                  value={activeDraft.codec}
                  onChange={(e) =>
                    setDraft({
                      ...activeDraft,
                      codec: e.target.value as VideoCodec,
                    })
                  }
                  className="w-full rounded-xl border border-chrome-300 bg-chrome-50 px-3 py-2 text-xs text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
                >
                  <option value="HEVC">HEVC</option>
                  <option value="H.264">H.264</option>
                  <option value="AV1">AV1</option>
                  <option value="auto">auto</option>
                </select>
              </div>
              <div>
                <label className="mb-1 block text-xs font-medium text-ink-700">
                  窗口模式
                </label>
                <select
                  value={activeDraft.display_mode}
                  onChange={(e) =>
                    setDraft({
                      ...activeDraft,
                      display_mode: e.target.value as DisplayMode,
                    })
                  }
                  className="w-full rounded-xl border border-chrome-300 bg-chrome-50 px-3 py-2 text-xs text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
                >
                  <option value="borderless">borderless</option>
                  <option value="fullscreen">fullscreen</option>
                  <option value="windowed">windowed</option>
                </select>
              </div>
              <div>
                <label className="mb-1 block text-xs font-medium text-ink-700">
                  系统快捷键捕获
                </label>
                <select
                  value={activeDraft.capture_system_keys}
                  onChange={(e) =>
                    setDraft({
                      ...activeDraft,
                      capture_system_keys: e.target.value as CaptureSystemKeys,
                    })
                  }
                  className="w-full rounded-xl border border-chrome-300 bg-chrome-50 px-3 py-2 text-xs text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
                >
                  <option value="never">never</option>
                  <option value="fullscreen">fullscreen</option>
                  <option value="always">always</option>
                </select>
              </div>
              <div>
                <label className="mb-1 block text-xs font-medium text-ink-700">
                  音频声道
                </label>
                <select
                  value={activeDraft.audio_config}
                  onChange={(e) =>
                    setDraft({
                      ...activeDraft,
                      audio_config: e.target.value as AudioConfig,
                    })
                  }
                  className="w-full rounded-xl border border-chrome-300 bg-chrome-50 px-3 py-2 text-xs text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
                >
                  <option value="stereo">stereo</option>
                  <option value="5.1-surround">5.1-surround</option>
                  <option value="7.1-surround">7.1-surround</option>
                </select>
              </div>
            </div>

            <div className="mt-5 grid grid-cols-2 gap-3 border-t border-chrome-200 pt-4 text-xs text-ink-700 md:grid-cols-3">
              {(
                [
                  ["yuv444", "YUV 4:4:4 文字清晰"],
                  ["vsync", "垂直同步 (V-Sync)"],
                  ["frame_pacing", "帧节奏平滑"],
                  ["absolute_mouse", "绝对鼠标（办公）"],
                  ["multi_controller", "多手柄直通"],
                  ["background_gamepad", "后台手柄输入"],
                  ["performance_overlay", "性能统计浮层"],
                  ["quit_after", "退出时关闭远程应用"],
                  ["keep_awake", "串流防休眠"],
                ] as const
              ).map(([field, label]) => (
                <label key={field} className="flex items-center gap-2">
                  <input
                    type="checkbox"
                    checked={Boolean(activeDraft[field])}
                    onChange={(e) =>
                      setDraft({ ...activeDraft, [field]: e.target.checked })
                    }
                    className="accent-brand-600"
                  />
                  {label}
                </label>
              ))}
            </div>

            <div className="mt-6 flex items-center justify-between border-t border-chrome-200 pt-4">
              {!activeDraft.builtin ? (
                <button
                  type="button"
                  onClick={() => handleDeleteDraft(activeDraft.id)}
                  className="inline-flex items-center gap-1.5 rounded-xl border border-rose-200 bg-rose-50 px-3.5 py-2 text-xs font-medium text-rose-600 transition hover:bg-rose-100"
                >
                  <Trash2 className="h-3.5 w-3.5" strokeWidth={1.75} />
                  {isNewDraft ? "放弃新建" : "删除预设"}
                </button>
              ) : (
                <span className="text-[11px] text-ink-400">
                  内置预设可修改参数，不可删除
                </span>
              )}

              <button
                type="button"
                onClick={handleSaveDraft}
                className="inline-flex items-center gap-1.5 rounded-xl bg-brand-600 px-5 py-2 text-xs font-semibold text-white transition hover:bg-brand-700"
              >
                <Save className="h-3.5 w-3.5" strokeWidth={1.75} />
                保存预设
              </button>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
