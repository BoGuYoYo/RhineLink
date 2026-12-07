import { useEffect, useState } from "react";
import { Copy, RefreshCw, Trash2 } from "lucide-react";
import { api, isTauriRuntime, type SunshinePairedClient } from "@/api/tauri";
import { useAppStore } from "@/stores/appStore";
import {
  Disclosure,
  Dot,
  InsetGroup,
  PageHeader,
  SegmentedControl,
  SettingRow,
  SpringButton,
  Switch,
  type SegmentOption,
} from "@/components/ui";

type AccessTab = "trusted" | "paired";

const ACCESS_TABS: ReadonlyArray<SegmentOption<AccessTab>> = [
  { value: "trusted", label: "已互信控制端" },
  { value: "paired", label: "已配对 Moonlight" },
];

export function HostSettings() {
  const { config, hostInfo, refreshHostInfo, toggleHost, saveConfig, applyConfig, pushToast } =
    useAppStore();

  const [selectedGpu, setSelectedGpu] = useState("");
  const [selectedOutput, setSelectedOutput] = useState("");
  const [allowLan, setAllowLan] = useState(true);
  const [busy, setBusy] = useState(false);
  const [bindUser, setBindUser] = useState("");
  const [bindPassword, setBindPassword] = useState("");
  const [sunshineClients, setSunshineClients] = useState<SunshinePairedClient[]>([]);
  const [accessTab, setAccessTab] = useState<AccessTab>("trusted");

  useEffect(() => {
    refreshHostInfo();
    if (isTauriRuntime()) {
      api
        .listLocalSunshineClients()
        .then(setSunshineClients)
        .catch(() => {});
    }
  }, []);

  useEffect(() => {
    if (!hostInfo || !config) return;
    setSelectedGpu(
      config.host.adapter_name ||
        hostInfo.gpus.find((g) => g.recommended)?.name ||
        hostInfo.gpus[0]?.name ||
        ""
    );
    setSelectedOutput(config.host.output_name || "");
    setBindUser((prev) => prev || config.host.sunshine_user || "");
  }, [hostInfo, config]);

  const handleBind = async () => {
    if (!bindUser.trim() || !bindPassword) {
      pushToast("warn", "请填写用户名与密码");
      return;
    }
    setBusy(true);
    try {
      await api.bindSunshineCredentials(bindUser.trim(), bindPassword);
      setBindPassword("");
      await refreshHostInfo();
      pushToast("success", "凭据已绑定");
    } catch (err) {
      pushToast("error", String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleInit = async () => {
    setBusy(true);
    try {
      const res = await api.initSunshine(selectedGpu, selectedOutput, allowLan);
      pushToast("success", `已同步 ${res.synced_apps.length} 个应用`);
      await refreshHostInfo();
    } catch (err) {
      pushToast("error", String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleSyncApps = async () => {
    setBusy(true);
    try {
      const list = await api.syncSunshineApps();
      pushToast("success", `已同步 ${list.length} 个应用`);
    } catch (err) {
      pushToast("error", String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleRevoke = async (keyId: string) => {
    try {
      await api.revokeTrustedClient(keyId);
      applyConfig(await api.getConfig());
      pushToast("info", "已撤销");
    } catch (err) {
      pushToast("error", String(err));
    }
  };

  const handleUnpair = async (uuid: string) => {
    try {
      await api.unpairSunshineClient(uuid);
      setSunshineClients((prev) => prev.filter((x) => x.uuid !== uuid));
      pushToast("info", "已解除配对");
    } catch (err) {
      pushToast("error", String(err));
    }
  };

  const agentRunning = hostInfo?.agent_running ?? false;
  const sunshineRunning = hostInfo?.sunshine_service.running ?? false;

  return (
    <div className="mx-auto max-w-[720px] space-y-5">
      <PageHeader
        title="被控端"
        actions={
          <SpringButton
            variant="ghost"
            size="sm"
            onClick={() => refreshHostInfo()}
            aria-label="刷新"
          >
            <RefreshCw className="h-3.5 w-3.5" strokeWidth={2} />
          </SpringButton>
        }
      />

      <InsetGroup title="状态">
        <SettingRow
          label="控制通道"
          hint={hostInfo?.agent_address ?? "未运行"}
          icon={<Dot tone={agentRunning ? "green" : "neutral"} />}
        >
          <Switch checked={agentRunning} onChange={(v) => toggleHost(v)} />
        </SettingRow>
        <SettingRow
          label="Sunshine"
          hint={hostInfo?.sunshine_service.state_text ?? "检测中"}
          icon={<Dot tone={sunshineRunning ? "green" : "neutral"} />}
        >
          <Switch
            checked={sunshineRunning}
            onChange={async (v) => {
              try {
                await api.toggleManagedSunshine(v);
                await refreshHostInfo();
              } catch (err) {
                pushToast("error", String(err));
              }
            }}
          />
        </SettingRow>
        <SettingRow
          label="MAC 地址"
          hint={hostInfo?.primary_mac ?? "未检测到"}
          onClick={
            hostInfo?.primary_mac
              ? () => {
                  navigator.clipboard.writeText(hostInfo.primary_mac!).catch(() => {});
                  pushToast("success", "已复制");
                }
              : undefined
          }
        >
          {hostInfo?.primary_mac && (
            <Copy className="h-3.5 w-3.5 text-ink-400" strokeWidth={2} />
          )}
        </SettingRow>
      </InsetGroup>

      <InsetGroup title="串流配置">
        <SettingRow label="编码显卡">
          <select
            value={selectedGpu}
            onChange={(e) => setSelectedGpu(e.target.value)}
            className="h-8 max-w-[220px] rounded-control bg-chrome-100 px-2 text-body text-ink-900 focus:bg-white"
          >
            {(hostInfo?.gpus ?? []).map((g) => (
              <option key={g.name} value={g.name}>
                {g.name}
                {g.is_virtual ? " · 虚拟" : g.recommended ? " · 推荐" : ""}
              </option>
            ))}
          </select>
        </SettingRow>
        <SettingRow label="默认显示器">
          <select
            value={selectedOutput}
            onChange={(e) => setSelectedOutput(e.target.value)}
            className="h-8 max-w-[220px] rounded-control bg-chrome-100 px-2 text-body text-ink-900 focus:bg-white"
          >
            <option value="">自动主屏</option>
            {(hostInfo?.displays ?? []).map((d) => (
              <option key={d.device_name} value={d.device_name}>
                {d.width}×{d.height}@{d.refresh_hz}
                {d.is_primary ? " · 主屏" : ""}
                {d.is_virtual ? " · 虚拟" : ""}
              </option>
            ))}
          </select>
        </SettingRow>
        <SettingRow label="虚拟屏方案">
          <select
            value={config?.host.virtual_display ?? "none"}
            onChange={(e) =>
              config &&
              saveConfig({
                ...config,
                host: { ...config.host, virtual_display: e.target.value },
              })
            }
            className="h-8 rounded-control bg-chrome-100 px-2 text-body text-ink-900 focus:bg-white"
          >
            <option value="parsec">Parsec</option>
            <option value="vdd">VDD</option>
            <option value="none">不使用</option>
          </select>
        </SettingRow>
        <SettingRow label="放行局域网">
          <Switch checked={allowLan} onChange={setAllowLan} />
        </SettingRow>
        <SettingRow label="对未互信设备隐藏硬件信息">
          <Switch
            checked={!(config?.host.expose_device_fingerprint ?? false)}
            onChange={(hide) =>
              config &&
              saveConfig({
                ...config,
                host: { ...config.host, expose_device_fingerprint: !hide },
              })
            }
          />
        </SettingRow>
        <div className="flex justify-end gap-2 px-3.5 py-3">
          <SpringButton variant="secondary" disabled={busy} onClick={handleSyncApps}>
            同步应用
          </SpringButton>
          <SpringButton variant="primary" disabled={busy} onClick={handleInit}>
            初始化 Sunshine
          </SpringButton>
        </div>
      </InsetGroup>

      <Disclosure
        title="绑定已有 Sunshine 账号"
        summary={hostInfo?.sunshine_creds_configured ? "已绑定" : undefined}
      >
        <div className="flex flex-wrap items-center gap-2">
          <input
            value={bindUser}
            onChange={(e) => setBindUser(e.target.value)}
            placeholder="用户名"
            className="h-8 w-36 rounded-control bg-chrome-100 px-2.5 font-mono text-body text-ink-900 placeholder:text-ink-300 focus:bg-white"
          />
          <input
            type="password"
            value={bindPassword}
            onChange={(e) => setBindPassword(e.target.value)}
            placeholder="密码"
            className="h-8 w-36 rounded-control bg-chrome-100 px-2.5 font-mono text-body text-ink-900 placeholder:text-ink-300 focus:bg-white"
          />
          <SpringButton variant="primary" size="sm" disabled={busy} onClick={handleBind}>
            绑定
          </SpringButton>
        </div>
      </Disclosure>

      <InsetGroup title="设备权限">
        <div className="p-3">
          <SegmentedControl
            options={ACCESS_TABS}
            value={accessTab}
            onChange={setAccessTab}
            className="w-full"
            ariaLabel="设备权限"
          />
        </div>

        {accessTab === "trusted" ? (
          (config?.trusted_clients ?? []).length === 0 ? (
            <p className="px-3.5 py-3.5 text-body text-ink-400">暂无已互信控制端</p>
          ) : (
            config?.trusted_clients.map((c) => (
              <SettingRow key={c.key_id} label={c.name} hint={c.key_id}>
                <button
                  type="button"
                  onClick={() => handleRevoke(c.key_id)}
                  aria-label="撤销"
                  className="press rounded-control p-1.5 text-ink-400 hover:bg-system-red/12 hover:text-system-red"
                >
                  <Trash2 className="h-4 w-4" strokeWidth={2} />
                </button>
              </SettingRow>
            ))
          )
        ) : sunshineClients.length === 0 ? (
          <p className="px-3.5 py-3.5 text-body text-ink-400">暂无已配对客户端</p>
        ) : (
          sunshineClients.map((c) => (
            <SettingRow
              key={c.uuid}
              label={c.name || "Moonlight Client"}
              hint={c.uuid}
            >
              <button
                type="button"
                onClick={() => handleUnpair(c.uuid)}
                className="press text-body text-system-red"
              >
                解除
              </button>
            </SettingRow>
          ))
        )}
      </InsetGroup>
    </div>
  );
}
