import { fireEvent, render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { beforeEach, describe, expect, it } from "vitest";
import { LatencyBadge } from "@/components/LatencyBadge";
import { Sidebar } from "@/components/Sidebar";
import { Devices } from "@/pages/Devices";
import { Network } from "@/pages/Network";
import { useAppStore } from "@/stores/appStore";

describe("LatencyBadge", () => {
  it("renders direct latency cleanly", () => {
    render(
      <LatencyBadge
        online={true}
        link={{ kind: "direct", endpoint: "192.168.1.10:41641" }}
        latencyMs={12}
      />
    );
    expect(screen.getByText(/直连 12ms/)).toBeInTheDocument();
  });

  it("renders DERP relay warning badge", () => {
    render(
      <LatencyBadge
        online={true}
        link={{ kind: "relay", region: "hkg" }}
        latencyMs={76}
      />
    );
    expect(screen.getByText(/DERP\(hkg\) 76ms/)).toBeInTheDocument();
  });

  it("renders offline state", () => {
    render(
      <LatencyBadge
        online={false}
        link={{ kind: "unknown" }}
        latencyMs={null}
      />
    );
    expect(screen.getByText("离线")).toBeInTheDocument();
  });
});

describe("useAppStore", () => {
  beforeEach(() => {
    useAppStore.setState({
      transfers: [],
      runtimeProgress: {},
      selectedDeviceIp: null,
      devicesViewMode: "detail",
    });
  });

  it("upserts transfer progress without duplicating transfer_id", () => {
    const store = useAppStore.getState();
    store.upsertTransferProgress({
      transfer_id: "tx-1",
      filename: "report.pdf",
      target_host: "702-25",
      method: "agent",
      bytes_sent: 4096,
      total_bytes: 8192,
      percent: 50,
      status: "running",
      message: null,
    });
    store.upsertTransferProgress({
      transfer_id: "tx-1",
      filename: "report.pdf",
      target_host: "702-25",
      method: "agent",
      bytes_sent: 8192,
      total_bytes: 8192,
      percent: 100,
      status: "completed",
      message: "done",
    });

    const list = useAppStore.getState().transfers;
    expect(list.filter((t) => t.transfer_id === "tx-1")).toHaveLength(1);
    expect(list[0].percent).toBe(100);
  });

  it("returns false from connect() on failure without throwing", async () => {
    const ok = await useAppStore.getState().connect({
      hostIp: "100.64.0.99",
      hostName: "Missing-Host",
      profileId: "office",
    });
    expect(ok).toBe(false);
  });

  it("tracks runtime download progress per component", () => {
    const store = useAppStore.getState();
    store.applyRuntimeProgress({
      component: "moonlight",
      stage: "downloading",
      version: "v6.2.0",
      bytes_downloaded: 1024,
      total_bytes: 2048,
      percent: 50,
      message: "下载中",
    });
    expect(useAppStore.getState().runtimeProgress["moonlight"]?.percent).toBe(
      50
    );
  });

  it("selects device and switches detail/all view modes", () => {
    const store = useAppStore.getState();
    store.setDevicesViewMode("all");
    expect(useAppStore.getState().devicesViewMode).toBe("all");
    store.selectDevice("100.99.15.25");
    expect(useAppStore.getState().selectedDeviceIp).toBe("100.99.15.25");
    expect(useAppStore.getState().devicesViewMode).toBe("detail");
  });
});

describe("Light Desktop Workspace (Sidebar + Devices Hero)", () => {
  beforeEach(() => {
    useAppStore.setState({
      selectedDeviceIp: "100.99.15.25",
      devicesViewMode: "detail",
      config: {
        version: 2,
        role: ["host", "client"],
        autostart: false,
        language: "zh-CN",
        log_level: "info",
        hotkey: "Ctrl+Alt+Shift+R",
        onboarding_completed: true,
        network_mode: "easytier",
        easytier: {
          enabled: true,
          network_name: "rhine-demo",
          public_nodes: ["tcp://et1.fuis.top:11010"],
          virtual_ipv4: "",
          rpc_port: 15898,
          latency_first: true,
          enable_kcp_proxy: false,
          private_mode: false,
        },
        github_mirror: "",
        paths: { easytier: "", tailscale: "", sunshine: "", moonlight: "" },
        host: {
          enabled: true,
          agent_port: 47100,
          adapter_name: "",
          output_name: "",
          virtual_display: "none",
          download_dir: "%USERPROFILE%\\Downloads\\RhineLink",
          allowed_download_roots: [],
          sunshine_user: "rhinelink",
          expose_device_fingerprint: false,
        },
        client: {
          default_profile: "office",
          clipboard_sync: "both",
          show_session_overlay: true,
        },
        devices: [],
        profile: [
          {
            id: "office",
            name: "办公清晰",
            description: "原生 60fps",
            builtin: true,
            resolution: "native",
            fps: 60,
            bitrate_kbps: 20000,
            codec: "HEVC",
            yuv444: true,
            vsync: true,
            frame_pacing: true,
            absolute_mouse: true,
            display_mode: "borderless",
            capture_system_keys: "fullscreen",
            audio_config: "stereo",
            multi_controller: false,
            background_gamepad: false,
            performance_overlay: false,
            quit_after: false,
            keep_awake: true,
            host_app: "RL·Desktop",
            host_actions: ["keep_awake"],
          },
        ],
        trusted_clients: [],
      },
      tailscale: {
        version: "1.106.4",
        backend_state: "Running",
        logged_in: true,
        self_node: {
          id: "self",
          hostname: "WORKSTATION",
          dns_name: "workstation.ts.net",
          ip4: "100.99.15.12",
          os: "windows",
          online: true,
          is_self: true,
          last_seen: null,
          link: { kind: "direct", endpoint: "local" },
          latency_ms: 1,
          rhinelink: null,
        },
        peers: [
          {
            id: "p1",
            hostname: "702-25",
            dns_name: "702-25.ts.net",
            ip4: "100.99.15.25",
            os: "windows",
            online: true,
            is_self: false,
            last_seen: null,
            link: { kind: "direct", endpoint: "192.168.1.25:41641" },
            latency_ms: 8,
            rhinelink: {
              hostname: "702-25",
              version: "0.1.0",
              sunshine_ready: true,
              paired_with_client: true,
              trusted: true,
              capabilities: ["files"],
              mac_address: "AA:BB:CC:DD:EE:25",
              gpu_name: "NVIDIA GeForce RTX 4070",
            },
          },
          {
            id: "p2",
            hostname: "S-44",
            dns_name: "s-44.ts.net",
            ip4: "100.99.15.44",
            os: "windows",
            online: false,
            is_self: false,
            last_seen: null,
            link: { kind: "unknown" },
            latency_ms: null,
            rhinelink: null,
          },
        ],
      },
    });
  });

  it("renders selected peer hero focus card, action dock, quick launch, and switches peer via sidebar", () => {
    render(
      <MemoryRouter initialEntries={["/"]}>
        <Sidebar />
        <Devices />
      </MemoryRouter>
    );

    expect(screen.getByRole("heading", { name: "702-25" })).toBeInTheDocument();
    expect(screen.getByText("开始远程控制")).toBeInTheDocument();
    expect(screen.getByText("办公模式")).toBeInTheDocument();
    expect(screen.getByText("游戏模式")).toBeInTheDocument();
    expect(screen.getByText("快速启动")).toBeInTheDocument();

    // Click PIN pairing button to open 4-digit PIN modal
    fireEvent.click(screen.getByRole("button", { name: /PIN 配对/ }));
    expect(screen.getByText(/首次连接需完成 Moonlight 配对/)).toBeInTheDocument();
    expect(screen.getByText("4829")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "取消配对" }));

    // Switch to offline peer via sidebar
    fireEvent.click(screen.getByRole("button", { name: /S-44/ }));
    expect(screen.getByRole("heading", { name: "S-44" })).toBeInTheDocument();
    expect(screen.getByText("发送 WOL 远程唤醒")).toBeInTheDocument();

    // Switch to all devices view
    fireEvent.click(screen.getByRole("button", { name: "全部设备" }));
    expect(screen.getByRole("heading", { name: "全部设备" })).toBeInTheDocument();
  });

  it("renders EasyTier zero-install network settings, connector telemetry, and recovery banner", () => {
    useAppStore.setState({
      easytierStatus: {
        running: true,
        elevated_supervisor: true,
        version: "EasyTier 2.6.4",
        virtual_ipv4: null,
        hostname: "ZEPHYR",
        network_name: "rhine-demo",
        has_secret: true,
        nat_type: "PortRestricted",
        peer_count: 0,
        rpc_port: 15898,
        connectors: [
          { url: "tcp://public.easytier.top:11010", status: "disconnected" },
        ],
        last_error: null,
      },
    });
    render(
      <MemoryRouter initialEntries={["/network"]}>
        <Network />
      </MemoryRouter>
    );

    expect(screen.getByText("虚拟组网与免装穿透")).toBeInTheDocument();
    expect(screen.getByText("EasyTier 内置绿色版")).toBeInTheDocument();
    expect(screen.getByText("生成随机房间")).toBeInTheDocument();
    expect(screen.getByText("粘贴口令并加入")).toBeInTheDocument();
    expect(screen.getByText("等待节点连通...")).toBeInTheDocument();
    expect(screen.getByText("恢复推荐公共节点并重连")).toBeInTheDocument();
    expect(screen.getByText("未连通")).toBeInTheDocument();
  });
});
