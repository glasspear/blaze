import { useEffect, useRef, useState } from "react";
import { ChevronUp, RefreshCw, Smartphone, Terminal, Unplug, Usb } from "lucide-react";
import type { PendingSyncItem, PendingSyncSummary, SyncProgress, WatchStatus } from "../types";

interface WatchDockProps {
  status: WatchStatus;
  watchConnected: boolean;
  devMode: boolean;
  syncing: boolean;
  syncProgress: SyncProgress | null;
  pendingSync: PendingSyncSummary | null;
  ejecting: boolean;
  bridgeBusy: boolean;
  bridgeUrl: string;
  bridgeToken: string;
  bridgeHasSavedToken: boolean;
  onChangeBridgeUrl: (url: string) => void;
  onChangeBridgeToken: (token: string) => void;
  onBridgeConnect: () => Promise<void>;
  onBridgeDisconnect: () => Promise<void>;
  onEject: () => Promise<void>;
  onSync: () => Promise<void>;
  onNavigatePending: (item: PendingSyncItem) => void;
  onRemovePending: (id: string) => Promise<void>;
}

export function WatchDock({
  status,
  watchConnected,
  devMode,
  syncing,
  syncProgress,
  pendingSync,
  ejecting,
  bridgeBusy,
  bridgeUrl,
  bridgeToken,
  bridgeHasSavedToken,
  onChangeBridgeUrl,
  onChangeBridgeToken,
  onBridgeConnect,
  onBridgeDisconnect,
  onEject,
  onSync,
  onNavigatePending,
  onRemovePending,
}: WatchDockProps) {
  const [open, setOpen] = useState(false);
  const wrapRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    const onDocClick = (e: MouseEvent) => {
      if (wrapRef.current && !wrapRef.current.contains(e.target as Node)) {
        setOpen(false);
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setOpen(false);
    };
    document.addEventListener("mousedown", onDocClick);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDocClick);
      document.removeEventListener("keydown", onKey);
    };
  }, [open]);

  const statusLabel = status.usb_drive_mounted
    ? "USB Mounted"
    : status.bridge_connected
    ? `Phone${status.bridge_battery_pct !== null ? ` · ${status.bridge_battery_pct}%` : ""}`
    : "Watch Offline";

  return (
    <div className="watch-dock-wrap" ref={wrapRef}>
      {open && (
        <div className="watch-dock-popover" role="dialog" aria-label="Watch connection">
          <div className="row between" style={{ gap: 8 }}>
            <span className="row" style={{ gap: 6, fontSize: 12, fontWeight: 600 }}>
              <Smartphone size={13} /> Phone Bridge
            </span>
            <span className={`pill ${status.bridge_connected ? "ok" : ""}`}>
              {status.bridge_connected
                ? `v${status.bridge_protocol_version ?? 5}${
                    status.bridge_battery_pct !== null
                      ? ` · ${status.bridge_battery_pct}%`
                      : ""
                  }`
                : "Offline"}
            </span>
          </div>

          {status.bridge_connected ? (
            <div className="row between" style={{ gap: 8 }}>
              <span className="muted" style={{ fontSize: 11, overflow: "hidden", textOverflow: "ellipsis" }}>
                {status.bridge_url ?? "Connected"}
                {status.bridge_firmware ? ` · FW ${status.bridge_firmware}` : ""}
              </span>
              <button
                type="button"
                className="btn sm"
                disabled={bridgeBusy}
                onClick={() => void onBridgeDisconnect()}
              >
                Unlink
              </button>
            </div>
          ) : (
            <div className="list" style={{ gap: 6 }}>
              <input
                className="input"
                type="text"
                placeholder="http://192.168.1.x:7842"
                value={bridgeUrl}
                onChange={(e) => onChangeBridgeUrl(e.target.value)}
                style={{ fontSize: 12, padding: "5px 8px" }}
              />
              <input
                className="input"
                type="password"
                placeholder={
                  bridgeHasSavedToken
                    ? "Saved token (leave blank to reuse)"
                    : "Pairing token"
                }
                value={bridgeToken}
                onChange={(e) => onChangeBridgeToken(e.target.value)}
                style={{ fontSize: 12, padding: "5px 8px" }}
              />
              <button
                type="button"
                className="btn sm primary"
                style={{ justifyContent: "center" }}
                disabled={bridgeBusy || !bridgeUrl.trim()}
                onClick={async () => {
                  await onBridgeConnect();
                  setOpen(false);
                }}
              >
                {bridgeBusy ? "Connecting..." : "Connect Phone"}
              </button>
            </div>
          )}

          {status.usb_drive_mounted && (
            <div
              className="row between"
              style={{ paddingTop: 8, borderTop: "1px solid var(--border)", gap: 8 }}
            >
              <span className="row" style={{ gap: 6, fontSize: 12 }}>
                <Usb size={13} /> USB Drive
              </span>
              <button
                type="button"
                className="btn sm"
                disabled={ejecting}
                onClick={() => void onEject()}
              >
                <Unplug size={12} /> {ejecting ? "Ejecting..." : "Eject"}
              </button>
            </div>
          )}

          {devMode && (
            <div
              className="row between"
              style={{ paddingTop: 8, borderTop: "1px solid var(--border)", gap: 8 }}
            >
              <span className="row" style={{ gap: 6, fontSize: 12 }}>
                <Terminal size={13} /> Dev Serial
              </span>
              <span className={`pill ${status.usb_serial_available ? "accent" : ""}`}>
                {status.usb_serial_available ? "Detected" : "Offline"}
              </span>
            </div>
          )}

          {pendingSync && pendingSync.total > 0 && (
            <div
              style={{
                paddingTop: 8,
                borderTop: "1px solid var(--border)",
                display: "flex",
                flexDirection: "column",
                gap: 4,
              }}
            >
              <div className="muted" style={{ fontSize: 11, fontWeight: 600 }}>
                {pendingSync.total} pending sync
              </div>
              <div className="pending-sync-list" style={{ maxHeight: 160, overflowY: "auto" }}>
                {pendingSync.items.map((item) => (
                  <div key={`${item.kind}:${item.id}`} className="pending-sync-item">
                    <button
                      type="button"
                      className="pending-sync-item-main"
                      onClick={() => {
                        onNavigatePending(item);
                        setOpen(false);
                      }}
                    >
                      <span className="pending-sync-item-title">{item.title}</span>
                      <span className="pending-sync-item-sub muted">{item.subtitle}</span>
                    </button>
                    <span
                      className={`pending-sync-action ${item.action === "remove" ? "remove" : ""}`}
                    >
                      {item.action}
                    </span>
                    {item.removable && (
                      <button
                        type="button"
                        className="pending-sync-remove"
                        aria-label={`Remove ${item.title} from sync queue`}
                        onClick={() => void onRemovePending(item.id)}
                      >
                        ×
                      </button>
                    )}
                  </div>
                ))}
              </div>
            </div>
          )}
        </div>
      )}

      <div className="watch-dock">
        <button
          type="button"
          className="watch-dock-status"
          onClick={() => setOpen((v) => !v)}
          aria-expanded={open}
        >
          <span className="row" style={{ gap: 7, minWidth: 0 }}>
            <span className={`watch-dock-dot ${watchConnected ? "online" : ""}`} />
            <span style={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
              {statusLabel}
            </span>
          </span>
          <span className="row" style={{ gap: 5, flexShrink: 0 }}>
            {pendingSync && pendingSync.total > 0 && (
              <span className="pill accent" style={{ padding: "1px 6px", fontSize: 10.5 }}>
                {pendingSync.total}
              </span>
            )}
            <ChevronUp
              size={13}
              style={{
                transform: open ? "rotate(180deg)" : undefined,
                transition: "transform 120ms ease",
                color: "var(--muted)",
              }}
            />
          </span>
        </button>

        <button
          type="button"
          className="btn primary sm"
          style={{ width: "100%", justifyContent: "center" }}
          disabled={!watchConnected || syncing}
          onClick={() => void onSync()}
        >
          <RefreshCw size={12} className={syncing ? "spin" : ""} />
          {syncing
            ? "Syncing..."
            : pendingSync && pendingSync.total > 0
            ? `Sync (${pendingSync.total})`
            : "Sync"}
        </button>

        {syncing && (
          <div className="sync-progress" role="status" aria-live="polite">
            <div
              className="sync-progress-text"
              title={
                syncProgress
                  ? `${syncProgress.stage}: ${syncProgress.detail}`
                  : "Starting sync..."
              }
            >
              {syncProgress
                ? `${syncProgress.stage}: ${syncProgress.detail}`
                : "Starting sync..."}
            </div>
            <div className="sync-progress-bar">
              <div
                className="sync-progress-fill"
                style={{
                  width: `${
                    syncProgress && syncProgress.total_steps > 0
                      ? Math.max(
                          8,
                          Math.round((syncProgress.step / syncProgress.total_steps) * 100)
                        )
                      : 8
                  }%`,
                }}
              />
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
