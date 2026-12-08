import { fireEvent, render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { LatencyBadge } from "@/components/LatencyBadge";
import { cn } from "@/components/ui";
import { Sidebar } from "@/components/Sidebar";
import { WindowTitleBar } from "@/components/WindowTitleBar";
import { Devices } from "@/pages/Devices";
import { Diagnostics } from "@/pages/Diagnostics";
import { Network } from "@/pages/Network";
import { Settings } from "@/pages/Settings";
import { useAppStore } from "@/stores/appStore";
import pkg from "../../package.json";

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

  it("renders relay warning badge", () => {
    render(
      <LatencyBadge
        online={true}
        link={{ kind: "relay", region: "hkg" }}
        latencyMs={76}
      />
    );
    expect(screen.getByText(/中继 76ms/)).toBeInTheDocument();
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

  it("renders selected peer detail with one-click start, preset segments, and switches peer via sidebar", () => {
    render(
      <MemoryRouter initialEntries={["/"]}>
        <Sidebar />
        <Devices />
      </MemoryRouter>
    );

    expect(screen.getByRole("heading", { name: "702-25" })).toBeInTheDocument();
    // 主路径：单一「开始控制」+ 预设分段胶囊（办公/游戏不再重复出现）
    expect(screen.getByRole("button", { name: /开始控制/ })).toBeInTheDocument();
    expect(screen.getByRole("radio", { name: "办公" })).toBeInTheDocument();
    expect(screen.getByRole("radio", { name: "游戏" })).toBeInTheDocument();
    expect(screen.getByRole("radio", { name: "弱网" })).toBeInTheDocument();
    expect(screen.getByText("快速启动")).toBeInTheDocument();

    // 底部工具栏瘦身为 4 个功能键（侧栏也有「传输」入口，故按全部匹配断言）
    expect(screen.getAllByRole("button", { name: /传输/ }).length).toBeGreaterThan(0);
    expect(screen.getAllByRole("button", { name: /测速/ }).length).toBeGreaterThan(0);
    expect(screen.getAllByRole("button", { name: /参数/ }).length).toBeGreaterThan(0);

    // 已互信设备不再展示互信/配对入口
    expect(screen.queryByRole("button", { name: /^互信$/ })).not.toBeInTheDocument();

    // Switch to offline peer via sidebar
    fireEvent.click(screen.getByRole("button", { name: /S-44/ }));
    expect(screen.getByRole("heading", { name: "S-44" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /远程唤醒/ })).toBeInTheDocument();

    // Switch to all devices view
    fireEvent.click(screen.getByRole("button", { name: "全部设备" }));
    expect(screen.getByRole("heading", { name: "全部设备" })).toBeInTheDocument();
  });

  it("renders EasyTier network page with segmented modes, status strip, and stalled banner", () => {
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

    expect(screen.getByRole("heading", { name: "虚拟组网" })).toBeInTheDocument();
    // 模式切换为分段控件，不再是三张大卡片
    expect(screen.getByRole("radio", { name: "EasyTier" })).toBeInTheDocument();
    expect(screen.getByRole("radio", { name: "局域网" })).toBeInTheDocument();
    expect(screen.getByRole("radio", { name: "Tailscale" })).toBeInTheDocument();

    // 快速组网：生成 / 复制 + 单输入框加入
    expect(screen.getByRole("button", { name: /生成房间/ })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /复制口令/ })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /加入/ })).toBeInTheDocument();

    // 运行中但 0 节点连通 → 浮出提示条
    expect(screen.getByText("等待节点连通...")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: /恢复推荐节点/ })).toBeInTheDocument();
    // 连接器状态徽章（状态条与徽章都可能含「未连通」字样）
    expect(screen.getAllByText(/未连通/).length).toBeGreaterThan(0);

    // 高级参数默认折叠
    expect(screen.getByRole("button", { name: /高级配置/ })).toHaveAttribute(
      "aria-expanded",
      "false"
    );
  });

  it("switches preset segment without auto-connecting, opens power menu from dock, and avoids nested buttons in sidebar", () => {
    const connectSpy = vi.fn().mockResolvedValue(true);
    const origConnect = useAppStore.getState().connect;
    useAppStore.setState({ connect: connectSpy });

    try {
      const { container, unmount } = render(
        <MemoryRouter initialEntries={["/"]}>
          <Sidebar />
          <Devices />
        </MemoryRouter>
      );

      // 侧栏不得存在 <a> 内嵌 <button>
      expect(container.querySelectorAll("a button")).toHaveLength(0);

      // 点击「游戏」仅切换预设选中态，不立即发起连接
      const gameRadio = screen.getByRole("radio", { name: "游戏" });
      fireEvent.click(gameRadio);
      expect(gameRadio).toHaveAttribute("aria-checked", "true");
      expect(connectSpy).not.toHaveBeenCalled();

      // 点击「开始控制」才用刚选中的 "game" 发起连接
      fireEvent.click(screen.getByRole("button", { name: /开始控制/ }));
      expect(connectSpy).toHaveBeenCalledTimes(1);
      expect(connectSpy).toHaveBeenCalledWith(
        expect.objectContaining({ hostIp: "100.99.15.25", profileId: "game" })
      );

      // 点击 Dock「电源」应弹出菜单（含锁屏/睡眠/重启/关机），而非直接执行锁屏
      fireEvent.click(screen.getByRole("button", { name: "电源" }));
      expect(screen.getByRole("menuitem", { name: "锁屏" })).toBeInTheDocument();
      expect(screen.getByRole("menuitem", { name: "关机" })).toBeInTheDocument();

      unmount();
    } finally {
      useAppStore.setState({ connect: origConnect });
    }
  });

  it("shows single trust action on untrusted peer and visible cancel button in PIN pair sheet", () => {
    useAppStore.setState({
      selectedDeviceIp: "100.99.15.38",
      tailscale: {
        ...useAppStore.getState().tailscale!,
        peers: [
          {
            id: "p-untrusted",
            hostname: "LAPTOP",
            dns_name: "laptop.et",
            ip4: "100.99.15.38",
            os: "windows",
            online: true,
            is_self: false,
            last_seen: null,
            link: { kind: "direct", endpoint: "et" },
            latency_ms: 15,
            rhinelink: {
              hostname: "LAPTOP",
              version: "0.1.1",
              sunshine_ready: true,
              paired_with_client: false,
              trusted: false,
              capabilities: ["trust"],
              mac_address: null,
              gpu_name: null,
            },
          },
        ],
      },
    });

    render(
      <MemoryRouter initialEntries={["/"]}>
        <Devices />
      </MemoryRouter>
    );

    // 互信按钮只出现一次
    expect(screen.getAllByRole("button", { name: /^互信$/ })).toHaveLength(1);

    // 点击 PIN 配对后，弹窗中既有 4 位 PIN 码，也有显式「取消」按钮
    fireEvent.click(screen.getByRole("button", { name: /PIN 配对/ }));
    expect(screen.getByText("4829")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "取消" })).toBeInTheDocument();
  });

  it("displays summary and expandable detail for ok diagnostic items", () => {
    useAppStore.setState({
      diagnostics: {
        generated_at: "2026-12-08T00:00:00Z",
        items: [
          {
            id: "net",
            title: "EasyTier 免装组网状态",
            severity: "ok",
            summary: "虚拟 IP: 10.126.126.12 · 延迟 8ms",
            detail: "NAT: PortRestricted",
            fix_action: null,
            fix_label: null,
          },
        ],
      },
    });

    render(
      <MemoryRouter initialEntries={["/diagnostics"]}>
        <Diagnostics />
      </MemoryRouter>
    );

    expect(screen.getByText("虚拟 IP: 10.126.126.12 · 延迟 8ms")).toBeInTheDocument();
    expect(screen.queryByText("NAT: PortRestricted")).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: /EasyTier 免装组网状态/ }));
    expect(screen.getByText("NAT: PortRestricted")).toBeInTheDocument();
  });

  it("displays package app version (not config schema v2) and setup wizard trigger in Settings", () => {
    useAppStore.setState({ showWizard: false });

    render(
      <MemoryRouter initialEntries={["/settings"]}>
        <Settings />
      </MemoryRouter>
    );

    expect(screen.getByText(`v${pkg.version}`)).toBeInTheDocument();
    expect(screen.queryByText("v2")).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "打开" }));
    expect(useAppStore.getState().showWizard).toBe(true);
  });

  it("preserves text colors alongside custom font-size tokens in cn()", () => {
    const merged = cn("bg-brand-600 text-white", "h-10 px-5 text-body rounded-group");
    expect(merged).toContain("text-white");
    expect(merged).toContain("text-body");
    expect(cn("mb-5 flex", "mb-0")).toBe("flex mb-0");
    expect(cn("text-brand-600", "text-system-red")).toBe("text-system-red");
  });

  it("renders frameless WindowTitleBar drag region and controls safely outside Tauri", () => {
    const { container } = render(<WindowTitleBar />);
    expect(container.querySelector("[data-tauri-drag-region]")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "最小化" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "最大化" })).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "隐藏到托盘" })).toBeInTheDocument();
  });
});
