import { useEffect, useState } from "react";
import { useLocation, useNavigate, useParams } from "react-router-dom";
import { ArrowLeft, Play, Sparkles } from "lucide-react";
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
import {
  InsetGroup,
  PageHeader,
  SegmentedControl,
  SettingRow,
  SpringButton,
  Switch,
  type SegmentOption,
} from "@/components/ui";

const DISPLAY_MODES: ReadonlyArray<SegmentOption<DisplayMode>> = [
  { value: "borderless", label: "无边框" },
  { value: "fullscreen", label: "全屏" },
  { value: "windowed", label: "窗口" },
];

const RESOLUTIONS = [
  { value: "native", label: "原生" },
  { value: "1280x720", label: "720p" },
  { value: "1920x1080", label: "1080p" },
  { value: "2560x1440", label: "2K" },
  { value: "3840x2160", label: "4K" },
];

const CODECS: ReadonlyArray<SegmentOption<VideoCodec>> = [
  { value: "HEVC", label: "HEVC" },
  { value: "H.264", label: "H.264" },
  { value: "AV1", label: "AV1" },
  { value: "auto", label: "自动" },
];

export function Connect() {
  const { ip } = useParams();
  const navigate = useNavigate();
  const location = useLocation();
  const { config, tailscale, connect, pushToast } = useAppStore();

  const hostIp = decodeURIComponent(ip ?? "");
  const statePeer = (location.state as { peer?: TsPeer } | null)?.peer;
  const peer = statePeer ?? tailscale?.peers.find((p) => p.ip4 === hostIp) ?? null;
  const hostName = peer?.hostname ?? hostIp;

  const profiles = config?.profile ?? [];
  const [selectedId, setSelectedId] = useState(
    config?.client.default_profile ?? "office"
  );
  const selectedProfile = profiles.find((p) => p.id === selectedId) ?? profiles[0];

  const [pingRes, setPingRes] = useState<PingResult | null>(null);
  const [rec, setRec] = useState<ProfileRecommendation | null>(null);
  const [displays, setDisplays] = useState<DisplayInfo[]>([]);
  const [selectedDisplay, setSelectedDisplay] = useState("");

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
        pushToast("warn", `切换显示器未生效: ${String(err)}`);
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
    if (ok) navigate("/");
  };

  return (
    <div className="mx-auto max-w-[720px] space-y-5">
      <div className="flex items-center gap-3">
        <button
          type="button"
          onClick={() => navigate("/")}
          aria-label="返回"
          className="press flex h-8 w-8 items-center justify-center rounded-control text-ink-500 hover:bg-black/[0.05] hover:text-ink-900"
        >
          <ArrowLeft className="h-4 w-4" strokeWidth={2} />
        </button>
        <div className="min-w-0">
          <PageHeader title={hostName} className="mb-0" />
          <p className="mt-0.5 font-mono text-caption text-ink-400 tabular-nums">{hostIp}</p>
        </div>
      </div>

      {rec && (
        <div className="flex flex-wrap items-center gap-3 rounded-group bg-brand-50 px-4 py-3">
          <Sparkles className="h-4 w-4 shrink-0 text-brand-600" strokeWidth={2} />
          <span className="min-w-0 flex-1 text-body text-brand-700">{rec.reason}</span>
          <SpringButton variant="secondary" size="sm" onClick={() => setSelectedId(rec.profile_id)}>
            套用
          </SpringButton>
        </div>
      )}

      {profiles.length > 0 && (
        <section className="space-y-2">
          <h3 className="px-3 text-caption font-medium uppercase tracking-[0.04em] text-ink-500">
            场景预设
          </h3>
          {profiles.length <= 4 ? (
            <SegmentedControl
              options={profiles.map((p) => ({ value: p.id, label: p.name }))}
              value={selectedId}
              onChange={setSelectedId}
              className="w-full"
              ariaLabel="场景预设"
            />
          ) : (
            <div className="flex flex-wrap gap-1.5">
              {profiles.map((p) => {
                const active = p.id === selectedId;
                return (
                  <button
                    key={p.id}
                    type="button"
                    onClick={() => setSelectedId(p.id)}
                    className={`press h-8 rounded-control px-3 text-body font-medium ${
                      active
                        ? "bg-white text-ink-900 shadow-control"
                        : "bg-chrome-200/70 text-ink-500 hover:text-ink-900"
                    }`}
                  >
                    {p.name}
                  </button>
                );
              })}
            </div>
          )}
        </section>
      )}

      <InsetGroup title="本次连接">
        <SettingRow label="分辨率">
          <select
            value={resolution}
            onChange={(e) => setResolution(e.target.value)}
            className="h-8 rounded-control bg-chrome-100 px-2 text-body text-ink-900 focus:bg-white"
          >
            {RESOLUTIONS.map((r) => (
              <option key={r.value} value={r.value}>
                {r.label}
              </option>
            ))}
          </select>
        </SettingRow>

        <SettingRow label="帧率" hint={`${fps} FPS`}>
          <input
            type="range"
            min={30}
            max={144}
            step={15}
            value={fps}
            onChange={(e) => setFps(Number(e.target.value))}
            className="w-36 accent-brand-600"
          />
        </SettingRow>

        <SettingRow label="码率" hint={`${bitrateMbps} Mbps`}>
          <input
            type="range"
            min={4}
            max={150}
            step={2}
            value={bitrateMbps}
            onChange={(e) => setBitrateMbps(Number(e.target.value))}
            className="w-36 accent-brand-600"
          />
        </SettingRow>

        <SettingRow label="编码器">
          <SegmentedControl
            options={CODECS}
            value={codec}
            onChange={setCodec}
            size="sm"
            ariaLabel="编码器"
          />
        </SettingRow>

        <SettingRow label="显示模式">
          <SegmentedControl
            options={DISPLAY_MODES}
            value={displayMode}
            onChange={setDisplayMode}
            size="sm"
            ariaLabel="显示模式"
          />
        </SettingRow>

        {displays.length > 0 && (
          <SettingRow label="串流显示器">
            <select
              value={selectedDisplay}
              onChange={(e) => setSelectedDisplay(e.target.value)}
              className="h-8 max-w-[200px] rounded-control bg-chrome-100 px-2 text-body text-ink-900 focus:bg-white"
            >
              <option value="">保持当前</option>
              {displays.map((d) => (
                <option key={d.device_name} value={d.device_name}>
                  {d.width}×{d.height}@{d.refresh_hz}
                  {d.is_virtual ? " · 虚拟" : ""}
                </option>
              ))}
            </select>
          </SettingRow>
        )}

        <SettingRow label="文字清晰" hint="YUV 4:4:4">
          <Switch checked={yuv444} onChange={setYuv444} />
        </SettingRow>
        <SettingRow label="性能浮层">
          <Switch checked={perfOverlay} onChange={setPerfOverlay} />
        </SettingRow>
        <SettingRow label="自动配对">
          <Switch checked={autoPair} onChange={setAutoPair} />
        </SettingRow>
      </InsetGroup>

      <div className="flex items-center justify-between pt-1">
        <span className="font-mono text-caption text-ink-400 tabular-nums">
          {pingRes?.latency_ms != null ? `${pingRes.latency_ms}ms` : ""}
        </span>
        <SpringButton variant="primary" size="lg" onClick={handleLaunch}>
          <Play className="h-4 w-4 fill-current" strokeWidth={2} />
          启动串流
        </SpringButton>
      </div>
    </div>
  );
}
