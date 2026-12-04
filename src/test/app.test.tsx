import { render, screen } from "@testing-library/react";
import { describe, expect, it } from "vitest";
import { LatencyBadge } from "@/components/LatencyBadge";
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
      <LatencyBadge online={false} link={{ kind: "unknown" }} latencyMs={null} />
    );
    expect(screen.getByText("离线")).toBeInTheDocument();
  });
});

describe("useAppStore", () => {
  it("upserts transfer progress without duplicating transfer_id", () => {
    const store = useAppStore.getState();
    store.upsertTransferProgress({
      transfer_id: "tx-1",
      filename: "report.pdf",
      target_host: "Home-3070",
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
      target_host: "Home-3070",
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
    expect(useAppStore.getState().runtimeProgress["moonlight"]?.percent).toBe(50);
  });
});
