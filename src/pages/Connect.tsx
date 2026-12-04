import { useEffect, useState } from "react";
import { useLocation, useNavigate, useParams } from "react-router-dom";
import { ArrowLeft, Monitor, Play, Sparkles } from "lucide-react";
import {
  api,
  type DisplayInfo,
  type DisplayMode,
  type PingResult,
  type ProfileRecommendation,
  type TsPeer,
  type VideoCodec,
} from "@/api/tauri";
import { useAppStore } from "@/stores/appStore";

export function Connect() {
  const { ip } = useParams();
  const navigate = useNavigate();
  const location = useLocation();
  const { config, tailscale, connect, pushToast } = useAppStore();

  const hostIp = decodeURIComponent(ip ?? "");
  const statePeer = (location.state as { peer?: TsPeer } | null)?.peer;
  const peer =
    statePeer ?? tailscale?.peers.find((p) => p.ip4 === hostIp) ?? null;
  const hostName = peer?.hostname ?? hostIp;

  const profiles = config?.profile ?? [];
  const [selectedId, setSelectedId] = useState(
    config?.client.default_profile ?? "office"
  );
  const selectedProfile =
    profiles.find((p) => p.id === selectedId) ?? profiles[0];

  const [pingRes, setPingRes] = useState<PingResult | null>(null);
  const [rec, setRec] = useState<ProfileRecommendation | null>(null);
  const [displays, setDisplays] = useState<DisplayInfo[]>([]);
  const [selectedDisplay, setSelectedDisplay] = useState<string>("");

  const [resolution, setResolution] = useState("native");
  const [fps, setFps] = useState(60);
  const [bitrateMbps, setBitrateMbps] = useState(20);
  const [codec, setCodec] = useState<VideoCodec>("HEVC");
  const [yuv444, setYuv444] = useState(true);
  const [displayMode, setDisplayMode] = useState<DisplayMode>("borderless");
  const [perfOverlay, setPerfOverlay] = useState(false);
  const [autoPair, setAutoPair] = useState(true);

  useEffect(() => {
    if (!selectedProfile) return;
    setResolution(selectedProfile.resolution);
    setFps(selectedProfile.fps);
    setBitrateMbps(Math.round(selectedProfile.bitrate_kbps / 1000));
    setCodec(selectedProfile.codec);
    setYuv444(selectedProfile.yuv444);
    setDisplayMode(selectedProfile.display_mode);
    setPerfOverlay(selectedProfile.performance_overlay);
  }, [selectedProfile?.id]);

  useEffect(() => {
    if (!hostIp) return;
    let cancelled = false;
    setPingRes(null);
    setRec(null);
    setDisplays([]);
    setSelectedDisplay("");

    api
      .pingDevice(hostIp)
      .then(([p, r]) => {
        if (!cancelled) {
          setPingRes(p);
          setRec(r);
        }
      })
      .catch(() => {});

    api
      .getRemoteDisplays(hostIp)
      .then((list) => {
        if (!cancelled) setDisplays(list);
      })
      .catch(() => {});

    return () => {
      cancelled = true;
    };
  }, [hostIp]);

  const handleLaunch = async () => {
    if (selectedDisplay) {
      try {
        await api.selectRemoteDisplay(hostIp, selectedDisplay);
      } catch (err) {
        pushToast(
          "warn",
          `切换远程显示器未生效（将继续连接）: ${String(err)}`
        );
      }
    }
    const ok = await connect({
      hostIp,
      hostName,
      profileId: selectedId,
      autoPair,
      overrides: {
        resolution,
        fps,
        bitrate_kbps: bitrateMbps * 1000,
        codec,
        yuv444,
        display_mode: displayMode,
        performance_overlay: perfOverlay,
      },
    });
    if (ok) {
      navigate("/");
    }
  };

  return (
    <div className="mx-auto max-w-4xl space-y-6">
      <div className="flex items-center gap-3">
        <button
          type="button"
          onClick={() => navigate("/")}
          aria-label="返回设备详情"
          className="rounded-xl border border-chrome-200 bg-chrome-50 p-2 text-ink-700 transition hover:border-brand-500 hover:bg-white hover:text-brand-600"
        >
          <ArrowLeft className="h-4 w-4" strokeWidth={1.75} />
        </button>
        <div>
          <h1 className="text-[20px] font-bold tracking-tight text-ink-900">
            高级连接配置 · {hostName}
          </h1>
          <div className="font-mono text-xs text-ink-500">{hostIp}</div>
        </div>
      </div>

      {/* Link quality recommendation */}
      {rec && (
        <div
          className={`flex flex-wrap items-center justify-between gap-4 rounded-2xl border px-4 py-3 text-xs ${
            rec.game_ready
              ? "border-emerald-200 bg-emerald-50 text-emerald-800"
              : "border-amber-200 bg-amber-50 text-amber-800"
          }`}
        >
          <div className="flex items-center gap-2">
            <Sparkles className="h-4 w-4 shrink-0" strokeWidth={1.75} />
            <span>{rec.reason}</span>
          </div>
          <button
            type="button"
            onClick={() => setSelectedId(rec.profile_id)}
            className="shrink-0 rounded-lg border border-current bg-white/70 px-3 py-1 font-semibold transition hover:bg-white"
          >
            套用推荐预设
          </button>
        </div>
      )}

      {/* Profile Picker */}
      <div>
        <div className="mb-2.5 text-xs font-semibold text-ink-700">
          1. 选择场景预设
        </div>
        <div className="grid grid-cols-1 gap-3 md:grid-cols-3">
          {profiles.map((p) => {
            const active = p.id === selectedId;
            return (
              <button
                key={p.id}
                type="button"
                onClick={() => setSelectedId(p.id)}
                className={`rounded-2xl border p-4 text-left transition ${
                  active
                    ? "border-brand-500 bg-brand-50/60 shadow-card"
                    : "border-chrome-200 bg-white hover:border-chrome-300"
                }`}
              >
                <div className="flex items-center justify-between gap-2">
                  <span className="text-sm font-semibold text-ink-900">
                    {p.name}
                  </span>
                  <span className="font-mono text-[11px] font-medium text-brand-600">
                    {p.fps}fps · {Math.round(p.bitrate_kbps / 1000)}M
                  </span>
                </div>
                <p className="mt-1.5 text-xs leading-relaxed text-ink-500">
                  {p.description || p.host_app}
                </p>
              </button>
            );
          })}
        </div>
      </div>

      {/* Overrides panel */}
      <div className="rounded-2xl border border-chrome-200 bg-white p-5 shadow-card">
        <div className="mb-4 text-xs font-semibold text-ink-700">
          2. 本次连接参数微调（不修改永久预设）
        </div>

        <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
          <div>
            <label className="mb-1 block text-xs font-medium text-ink-700">
              分辨率
            </label>
            <select
              value={resolution}
              onChange={(e) => setResolution(e.target.value)}
              className="w-full rounded-xl border border-chrome-300 bg-chrome-50 px-3 py-2 text-xs text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
            >
              <option value="native">跟随本机原生分辨率 (native)</option>
              <option value="1280x720">1280 × 720 (720p)</option>
              <option value="1920x1080">1920 × 1080 (1080p)</option>
              <option value="2560x1440">2560 × 1440 (2K)</option>
              <option value="3840x2160">3840 × 2160 (4K)</option>
            </select>
          </div>

          <div>
            <label className="mb-1 block text-xs font-medium text-ink-700">
              目标帧率:{" "}
              <span className="font-mono font-semibold text-brand-600">
                {fps} FPS
              </span>
            </label>
            <input
              type="range"
              min={30}
              max={144}
              step={15}
              value={fps}
              onChange={(e) => setFps(Number(e.target.value))}
              className="mt-1.5 w-full accent-brand-600"
            />
          </div>

          <div>
            <label className="mb-1 block text-xs font-medium text-ink-700">
              视频码率:{" "}
              <span className="font-mono font-semibold text-brand-600">
                {bitrateMbps} Mbps
              </span>
            </label>
            <input
              type="range"
              min={4}
              max={150}
              step={2}
              value={bitrateMbps}
              onChange={(e) => setBitrateMbps(Number(e.target.value))}
              className="mt-1.5 w-full accent-brand-600"
            />
          </div>

          <div>
            <label className="mb-1 block text-xs font-medium text-ink-700">
              视频编码器
            </label>
            <select
              value={codec}
              onChange={(e) => setCodec(e.target.value as VideoCodec)}
              className="w-full rounded-xl border border-chrome-300 bg-chrome-50 px-3 py-2 text-xs text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
            >
              <option value="HEVC">HEVC (H.265 · 主流硬件编码推荐)</option>
              <option value="H.264">H.264 (最高兼容性)</option>
              <option value="AV1">AV1 (新一代硬件编码)</option>
              <option value="auto">自动协商 (auto)</option>
            </select>
          </div>

          <div>
            <label className="mb-1 block text-xs font-medium text-ink-700">
              显示模式
            </label>
            <select
              value={displayMode}
              onChange={(e) => setDisplayMode(e.target.value as DisplayMode)}
              className="w-full rounded-xl border border-chrome-300 bg-chrome-50 px-3 py-2 text-xs text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
            >
              <option value="borderless">无边框窗口 (办公切屏快)</option>
              <option value="fullscreen">独占全屏 (游戏最低延迟)</option>
              <option value="windowed">普通窗口</option>
            </select>
          </div>

          {displays.length > 0 && (
            <div>
              <label className="mb-1 flex items-center gap-1.5 text-xs font-medium text-ink-700">
                <Monitor className="h-3.5 w-3.5" strokeWidth={1.75} />
                被控端串流显示器
              </label>
              <select
                value={selectedDisplay}
                onChange={(e) => setSelectedDisplay(e.target.value)}
                className="w-full rounded-xl border border-chrome-300 bg-chrome-50 px-3 py-2 text-xs text-ink-900 focus:border-brand-500 focus:bg-white focus:outline-none"
              >
                <option value="">保持被控端当前配置</option>
                {displays.map((d) => (
                  <option key={d.device_name} value={d.device_name}>
                    {d.device_name} ({d.width}×{d.height}@{d.refresh_hz}Hz
                    {d.is_virtual ? " · 虚拟屏" : ""})
                  </option>
                ))}
              </select>
            </div>
          )}
        </div>

        <div className="mt-4 flex flex-wrap gap-5 border-t border-chrome-200 pt-4 text-xs text-ink-700">
          <label className="flex items-center gap-2">
            <input
              type="checkbox"
              checked={yuv444}
              onChange={(e) => setYuv444(e.target.checked)}
              className="accent-brand-600"
            />
            YUV 4:4:4 文字清晰模式
          </label>
          <label className="flex items-center gap-2">
            <input
              type="checkbox"
              checked={perfOverlay}
              onChange={(e) => setPerfOverlay(e.target.checked)}
              className="accent-brand-600"
            />
            显示 Moonlight 性能浮层 (Ctrl+Alt+Shift+S)
          </label>
          <label className="flex items-center gap-2">
            <input
              type="checkbox"
              checked={autoPair}
              onChange={(e) => setAutoPair(e.target.checked)}
              className="accent-brand-600"
            />
            未配对时自动通过 Agent 转发 PIN
          </label>
        </div>
      </div>

      <div className="flex items-center justify-between">
        <div className="font-mono text-xs text-ink-500">
          {pingRes?.latency_ms != null
            ? `最近测速延迟: ${pingRes.latency_ms}ms`
            : "准备就绪"}
        </div>
        <button
          type="button"
          onClick={handleLaunch}
          className="inline-flex items-center gap-2 rounded-xl bg-brand-600 px-6 py-2.5 text-sm font-semibold text-white shadow-hero transition hover:bg-brand-700"
        >
          <Play className="h-4 w-4 fill-white" strokeWidth={1.75} />
          立即启动串流
        </button>
      </div>
    </div>
  );
}
