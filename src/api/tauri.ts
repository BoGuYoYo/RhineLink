import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export type AppRole = "host" | "client";
export type NetworkMode = "easytier" | "tailscale" | "direct";
export type VideoCodec = "H.264" | "HEVC" | "AV1" | "auto";
export type DisplayMode = "fullscreen" | "borderless" | "windowed";
export type CaptureSystemKeys = "never" | "fullscreen" | "always";
export type AudioConfig = "stereo" | "5.1-surround" | "7.1-surround";

export const DEFAULT_EASYTIER_PUBLIC_NODES: string[] = [
  "tcp://et1.fuis.top:11010",
  "tcp://et-cn-02.kivotos.online:11010",
  "tcp://easytier.weiai.org.cn:11010",
  "tcp://net.vpspersonxu.xyz:11010",
];

export interface EasyTierConnectorStatus {
  url: string;
  status: "connected" | "connecting" | "disconnected" | string;
}

export interface EasyTierConfig {
  enabled: boolean;
  network_name: string;
  public_nodes: string[];
  virtual_ipv4: string;
  rpc_port: number;
  latency_first: boolean;
  enable_kcp_proxy: boolean;
  private_mode: boolean;
}

export interface EasyTierRuntimeStatus {
  running: boolean;
  elevated_supervisor: boolean;
  version: string | null;
  virtual_ipv4: string | null;
  hostname: string | null;
  network_name: string;
  has_secret: boolean;
  nat_type: string;
  peer_count: number;
  rpc_port: number;
  connectors: EasyTierConnectorStatus[];
  last_error: string | null;
}

export interface GeneratedEasyTierRoom {
  network_name: string;
  network_secret: string;
  invite_code: string;
}

export interface Profile {
  id: string;
  name: string;
  description: string;
  builtin: boolean;
  resolution: string;
  fps: number;
  bitrate_kbps: number;
  codec: VideoCodec;
  yuv444: boolean;
  vsync: boolean;
  frame_pacing: boolean;
  absolute_mouse: boolean;
  display_mode: DisplayMode;
  capture_system_keys: CaptureSystemKeys;
  audio_config: AudioConfig;
  multi_controller: boolean;
  background_gamepad: boolean;
  performance_overlay: boolean;
  quit_after: boolean;
  keep_awake: boolean;
  host_app: string;
  host_actions: string[];
}

export interface ProfileOverrides {
  resolution?: string;
  fps?: number;
  bitrate_kbps?: number;
  codec?: VideoCodec;
  yuv444?: boolean;
  display_mode?: DisplayMode;
  performance_overlay?: boolean;
  host_app?: string;
}

export interface ProfileRecommendation {
  profile_id: string;
  reason: string;
  game_ready: boolean;
  suggested_bitrate_kbps: number;
}

export interface ToolPathsConfig {
  easytier: string;
  tailscale: string;
  sunshine: string;
  moonlight: string;
}

export interface HostConfig {
  enabled: boolean;
  agent_port: number;
  adapter_name: string;
  output_name: string;
  virtual_display: string;
  download_dir: string;
  allowed_download_roots: string[];
  sunshine_user: string;
  expose_device_fingerprint: boolean;
}

export interface ClientConfig {
  default_profile: string;
  clipboard_sync: string;
  show_session_overlay: boolean;
}

export interface SavedDevice {
  name: string;
  ts_ip: string;
  mac: string;
  wol_relay: string;
  last_profile: string;
  last_connected_at: string | null;
  manual?: boolean;
}

export interface TrustedPeer {
  key_id: string;
  name: string;
  public_key_b64: string;
  added_at: string;
}

export interface AppConfig {
  version: number;
  role: AppRole[];
  autostart: boolean;
  language: string;
  log_level: string;
  hotkey: string;
  onboarding_completed: boolean;
  network_mode: NetworkMode;
  easytier: EasyTierConfig;
  github_mirror: string;
  paths: ToolPathsConfig;
  host: HostConfig;
  client: ClientConfig;
  devices: SavedDevice[];
  profile: Profile[];
  trusted_clients: TrustedPeer[];
}

export interface ToolInfo {
  name: string;
  found: boolean;
  managed: boolean;
  path: string | null;
  source:
    | "configured"
    | "managed_runtime"
    | "bundled_runtime"
    | "registry"
    | "default_path"
    | "path_env"
    | "missing";
  winget_id: string;
  download_url: string;
}

export type RuntimeComponent =
  | "easytier"
  | "moonlight"
  | "sunshine"
  | "sunshine_msi"
  | "tailscale";

export interface ManagedReceipt {
  component: string;
  version: string;
  asset_name: string;
  sha256: string;
  executable_rel: string;
  installed_at: string;
}

export interface RuntimeComponentStatus {
  component: RuntimeComponent;
  display_name: string;
  managed_installed: boolean;
  managed_version: string | null;
  managed_exe_path: string | null;
  bundled_installed: boolean;
  bundled_version: string | null;
  latest_version: string | null;
  latest_size_bytes: number | null;
  update_available: boolean;
}

export interface RuntimeDownloadProgress {
  component: string;
  stage:
    | "resolving"
    | "downloading"
    | "verifying"
    | "extracting"
    | "installing"
    | "done"
    | "error";
  version: string | null;
  bytes_downloaded: number;
  total_bytes: number;
  percent: number;
  message: string;
}

export interface DetectedTools {
  easytier: ToolInfo;
  tailscale: ToolInfo;
  sunshine: ToolInfo;
  moonlight: ToolInfo;
}

export type LinkKind =
  | { kind: "direct"; endpoint: string }
  | { kind: "relay"; region: string }
  | { kind: "unknown" };

export interface AgentHelloInfo {
  hostname: string;
  version: string;
  sunshine_ready: boolean;
  paired_with_client: boolean;
  trusted: boolean;
  capabilities: string[];
  mac_address: string | null;
  gpu_name: string | null;
}

export interface TsPeer {
  id: string;
  hostname: string;
  dns_name: string;
  ip4: string;
  os: string;
  online: boolean;
  is_self: boolean;
  last_seen: string | null;
  link: LinkKind;
  latency_ms: number | null;
  rhinelink: AgentHelloInfo | null;
}

export interface TailscaleSnapshot {
  version: string;
  backend_state: string;
  logged_in: boolean;
  self_node: TsPeer | null;
  peers: TsPeer[];
}

export interface PingResult {
  target_ip: string;
  link: LinkKind;
  latency_ms: number | null;
  raw_output: string;
}

export interface DisplayInfo {
  device_name: string;
  adapter_name: string;
  is_primary: boolean;
  is_virtual: boolean;
  width: number;
  height: number;
  refresh_hz: number;
  max_refresh_hz: number;
}

export interface GpuAdapterInfo {
  name: string;
  dedicated_vram_mb: number;
  is_virtual: boolean;
  supports_nvenc: boolean;
  supports_av1_encode: boolean;
  recommended: boolean;
}

export interface SunshineServiceStatus {
  installed: boolean;
  running: boolean;
  state_text: string;
}

export interface PendingTrustRequest {
  request_id: string;
  key_id: string;
  client_name: string;
  public_key_b64: string;
  verification_code: string;
  requested_at: string;
  requested_at_ts: number;
  expires_at_ts: number;
  remote_ip: string;
}

export interface HostRuntimeInfo {
  agent_running: boolean;
  agent_address: string | null;
  key_id: string;
  public_key_b64: string;
  sunshine_service: SunshineServiceStatus;
  sunshine_creds_configured: boolean;
  primary_mac: string | null;
  gpus: GpuAdapterInfo[];
  displays: DisplayInfo[];
  pending_trusts: PendingTrustRequest[];
}

export interface SunshineInitSummary {
  username: string;
  conf_path: string;
  firewall_tightened: boolean;
  synced_apps: string[];
}

export interface MoonlightPairStatusDto {
  paired: boolean;
  apps: string[];
  error: string | null;
}

export interface ManualPairStartInfo {
  host_ip: string;
  pin: string;
}

export interface ManualPairStatusEvent {
  state: "waiting" | "paired" | "failed" | "cancelled";
  host_ip: string;
  pin: string;
  apps: string[];
  message: string;
}

export interface SunshinePairedClient {
  uuid: string;
  name: string;
}

export interface SunshineApp {
  name: string;
  output?: string | null;
  cmd?: string | null;
  detached?: string[];
  index: number;
}

export interface TrustInitResponse {
  request_id: string;
  host_public_key_b64: string;
  verification_code: string;
  status: string;
}

export type SessionState =
  | "idle"
  | "pairing"
  | "starting"
  | "streaming"
  | "ending";

export interface SessionSnapshot {
  state: SessionState;
  host_ip: string | null;
  host_name: string | null;
  profile_id: string | null;
  profile_name: string | null;
  app_name: string | null;
  started_at: string | null;
  connect_ms: number | null;
  pid: number | null;
  last_error: string | null;
}

export interface TransferProgress {
  transfer_id: string;
  filename: string;
  target_host: string;
  method: string;
  bytes_sent: number;
  total_bytes: number;
  percent: number;
  status: "running" | "completed" | "failed";
  message: string | null;
}

export interface DiagItem {
  id: string;
  title: string;
  severity: "ok" | "warn" | "error";
  summary: string;
  detail: string;
  fix_action: string | null;
  fix_label: string | null;
}

export interface DiagnosticsReport {
  generated_at: string;
  items: DiagItem[];
}

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export const api = {
  getConfig: () => invoke<AppConfig>("get_config"),
  updateConfig: (newConfig: AppConfig) =>
    invoke<AppConfig>("update_config", { newConfig }),
  detectTools: () => invoke<DetectedTools>("detect_tools"),
  installDependencyWinget: (wingetId: string) =>
    invoke<void>("install_dependency_winget", { wingetId }),
  getRuntimeDir: () => invoke<string>("get_runtime_dir"),
  getRuntimeStatuses: (checkRemote = false) =>
    invoke<RuntimeComponentStatus[]>("get_runtime_statuses", { checkRemote }),
  installRuntimeComponent: (component: RuntimeComponent, mirror?: string) =>
    invoke<ManagedReceipt>("install_runtime_component_cmd", {
      component,
      mirror: mirror || null,
    }),
  installAllMissingRuntimes: (mirror?: string) =>
    invoke<string[]>("install_all_missing_runtimes_cmd", {
      mirror: mirror || null,
    }),
  removeRuntimeComponent: (component: RuntimeComponent) =>
    invoke<void>("remove_runtime_component_cmd", { component }),
  toggleManagedSunshine: (start: boolean) =>
    invoke<HostRuntimeInfo>("toggle_managed_sunshine_cmd", { start }),
  refreshTailscaleDevices: () =>
    invoke<TailscaleSnapshot>("refresh_tailscale_devices"),
  pingDevice: (targetIp: string) =>
    invoke<[PingResult, ProfileRecommendation]>("ping_device", { targetIp }),
  getHostRuntimeInfo: () => invoke<HostRuntimeInfo>("get_host_runtime_info"),
  toggleHostAgent: (enabled: boolean) =>
    invoke<HostRuntimeInfo>("toggle_host_agent", { enabled }),
  initSunshine: (adapterName: string, outputName: string, allowLan: boolean) =>
    invoke<SunshineInitSummary>("init_sunshine", {
      adapterName,
      outputName,
      allowLan,
    }),
  bindSunshineCredentials: (username: string, password: string) =>
    invoke<HostRuntimeInfo>("bind_sunshine_credentials_cmd", {
      username,
      password,
    }),
  syncSunshineApps: () => invoke<string[]>("sync_sunshine_apps_cmd"),
  checkMoonlightPaired: (hostIp: string) =>
    invoke<MoonlightPairStatusDto>("check_moonlight_paired_cmd", { hostIp }),
  startManualPair: (hostIp: string) =>
    invoke<ManualPairStartInfo>("start_manual_pair_cmd", { hostIp }),
  cancelManualPair: () => invoke<void>("cancel_manual_pair_cmd"),
  listLocalSunshineClients: () =>
    invoke<SunshinePairedClient[]>("list_local_sunshine_clients"),
  unpairSunshineClient: (uuid: string) =>
    invoke<void>("unpair_sunshine_client", { uuid }),
  respondTrustRequest: (requestId: string, approve: boolean) =>
    invoke<void>("respond_trust_request", { requestId, approve }),
  revokeTrustedClient: (keyId: string) =>
    invoke<void>("revoke_trusted_client", { keyId }),
  requestRemoteTrust: (hostIp: string) =>
    invoke<TrustInitResponse>("request_remote_trust", { hostIp }),
  checkRemoteTrust: (hostIp: string) =>
    invoke<boolean>("check_remote_trust", { hostIp }),
  getRemoteDisplays: (hostIp: string) =>
    invoke<DisplayInfo[]>("get_remote_displays", { hostIp }),
  getRemoteApps: (hostIp: string) =>
    invoke<SunshineApp[]>("get_remote_apps", { hostIp }),
  selectRemoteDisplay: (hostIp: string, outputName: string) =>
    invoke<void>("select_remote_display", { hostIp, outputName }),
  connectHost: (params: {
    hostIp: string;
    hostName: string;
    profileId: string;
    overrides?: ProfileOverrides;
    autoPair?: boolean;
  }) => invoke<SessionSnapshot>("connect_host", params),
  disconnectSession: (quitRemoteApp = false) =>
    invoke<void>("disconnect_session", { quitRemoteApp }),
  getSessionState: () => invoke<SessionSnapshot>("get_session_state"),
  saveProfile: (profile: Profile) => invoke<Profile[]>("save_profile", { profile }),
  deleteProfile: (profileId: string) =>
    invoke<Profile[]>("delete_profile", { profileId }),
  sendFile: (params: {
    filePath: string;
    hostIp: string;
    hostName: string;
    fallbackTaildrop: boolean;
  }) => invoke<TransferProgress>("send_file_cmd", params),
  remotePower: (hostIp: string, action: "lock" | "sleep" | "restart" | "shutdown") =>
    invoke<void>("remote_power_cmd", { hostIp, action }),
  wakeHost: (mac: string, relayIp?: string) =>
    invoke<void>("wake_host_cmd", { mac, relayIp }),
  runDiagnostics: (targetIp?: string) =>
    invoke<DiagnosticsReport>("run_diagnostics_cmd", { targetIp }),
  applyDiagnosticFix: (fixAction: string) =>
    invoke<string>("apply_diagnostic_fix", { fixAction }),
  exportDiagnosticsBundle: (report: DiagnosticsReport) =>
    invoke<string>("export_diagnostics_bundle_cmd", { report }),

  // EasyTier 免装组网与手动局域网设备
  getEasyTierStatus: () => invoke<EasyTierRuntimeStatus>("get_easytier_status"),
  generateEasyTierRoom: () =>
    invoke<GeneratedEasyTierRoom>("generate_easytier_room_cmd"),
  exportEasyTierInvite: () => invoke<string>("export_easytier_invite_cmd"),
  importEasyTierInvite: (inviteCode: string) =>
    invoke<AppConfig>("import_easytier_invite_cmd", { inviteCode }),
  saveEasyTierConfig: (params: {
    networkName: string;
    networkSecret?: string;
    publicNodes: string[];
    virtualIpv4: string;
    latencyFirst: boolean;
    enableKcpProxy: boolean;
    privateMode: boolean;
    enabled: boolean;
  }) =>
    invoke<AppConfig>("save_easytier_config_cmd", {
      networkName: params.networkName,
      networkSecret: params.networkSecret || null,
      publicNodes: params.publicNodes,
      virtualIpv4: params.virtualIpv4,
      latencyFirst: params.latencyFirst,
      enableKcpProxy: params.enableKcpProxy,
      privateMode: params.privateMode,
      enabled: params.enabled,
    }),
  toggleEasyTier: (start: boolean) =>
    invoke<EasyTierRuntimeStatus>("toggle_easytier_cmd", { start }),
  addManualDevice: (name: string, ip: string, mac?: string) =>
    invoke<AppConfig>("add_manual_device_cmd", {
      name,
      ip,
      mac: mac || null,
    }),
  removeManualDevice: (ip: string) =>
    invoke<AppConfig>("remove_manual_device_cmd", { ip }),

  onEvent: <T>(event: string, handler: (payload: T) => void): Promise<UnlistenFn> => {
    if (!isTauriRuntime()) {
      return Promise.resolve(() => {});
    }
    return listen<T>(event, (e) => handler(e.payload));
  },
};
