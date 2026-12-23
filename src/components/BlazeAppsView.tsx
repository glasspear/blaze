import { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";
import {
  CheckCircle2,
  Download,
  FolderOpen,
  Package,
  Pencil,
  Plus,
  RefreshCw,
  Trash2,
} from "lucide-react";
import type { AppCatalogEntry, CatalogAppView, InstallResult } from "../types";

interface Props {
  apps: CatalogAppView[];
  selectedAppId: string | null;
  watchConnected: boolean;
  checkingUpdates: boolean;
  onRefresh: (checkGithub: boolean) => Promise<void>;
  onInstalled?: () => void;
  onSelectApp: (id: string) => void;
  onToast: (kind: "ok" | "err", text: string) => void;
}

function emptyDraft(): AppCatalogEntry {
  return {
    id: "",
    name: "",
    app_id: "",
    watch_folder: "",
    app_type: "Activity",
    description: "",
    github_repo: null,
    asset_prefix: null,
    local_uapp_path: null,
    is_private: true,
  };
}

function slugifyId(name: string): string {
  return name
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 32);
}

function statusPill(view: CatalogAppView) {
  switch (view.status) {
    case "installed":
      return (
        <span className="pill ok">
          Installed{view.installed_version ? ` v${view.installed_version}` : ""}
        </span>
      );
    case "update_available":
      return (
        <span className="pill warn">
          Update available
          {view.available_version ? ` (v${view.available_version})` : ""}
        </span>
      );
    case "not_installed":
      return <span className="pill">Not installed</span>;
    default:
      return <span className="pill">Connect watch</span>;
  }
}

export function BlazeAppsView({
  apps,
  selectedAppId,
  watchConnected,
  checkingUpdates,
  onRefresh,
  onInstalled,
  onSelectApp,
  onToast,
}: Props) {
  const [installingId, setInstallingId] = useState<string | null>(null);
  const [showForm, setShowForm] = useState(false);
  const [draft, setDraft] = useState<AppCatalogEntry>(emptyDraft());
  const [editingBuiltin, setEditingBuiltin] = useState(false);
  const [customPath, setCustomPath] = useState("");
  const [confirmDeleteId, setConfirmDeleteId] = useState<string | null>(null);

  useEffect(() => {
    invoke<string>("get_custom_apps_path")
      .then(setCustomPath)
      .catch(() => {});
  }, []);

  const handleInstall = async (app: CatalogAppView, localOverride?: string) => {
    setInstallingId(app.entry.id);
    try {
      const res = await invoke<InstallResult>("install_blaze_app", {
        id: app.entry.id,
        localOverride: localOverride ?? null,
      });
      onToast("ok", res.message);
      await onRefresh(false);
      onInstalled?.();
    } catch (e) {
      onToast("err", String(e));
    } finally {
      setInstallingId(null);
    }
  };

  const handlePickAndInstall = async (app: CatalogAppView) => {
    const picked = await open({
      multiple: false,
      directory: false,
      filters: [{ name: "UNA Watch App", extensions: ["uapp"] }],
    });
    if (!picked || typeof picked !== "string") return;
    await handleInstall(app, picked);
  };

  const handlePickLocalPath = async (isDir: boolean) => {
    const picked = await open({
      multiple: false,
      directory: isDir,
      filters: isDir ? undefined : [{ name: "UNA Watch App", extensions: ["uapp"] }],
    });
    if (!picked || typeof picked !== "string") return;
    setDraft((prev) => ({ ...prev, local_uapp_path: picked }));
  };

  const handleEdit = (entry: AppCatalogEntry) => {
    setDraft({ ...entry });
    setEditingBuiltin(!entry.is_private);
    setShowForm(true);
  };

  const handleSaveDraft = async () => {
    const finalId = draft.id.trim() || slugifyId(draft.name);
    if (!finalId || !draft.name.trim() || !draft.watch_folder.trim()) {
      onToast("err", "Name and Watch Folder are required.");
      return;
    }
    try {
      await invoke("save_custom_blaze_app", {
        entry: {
          ...draft,
          id: finalId,
          name: draft.name.trim(),
          watch_folder: draft.watch_folder.trim(),
          app_id: draft.app_id.trim().toUpperCase(),
        },
      });
      setShowForm(false);
      setDraft(emptyDraft());
      setEditingBuiltin(false);
      onSelectApp(finalId);
      await onRefresh(false);
      onToast("ok", `Saved "${draft.name.trim()}" to private app list.`);
    } catch (e) {
      onToast("err", String(e));
    }
  };

  const handleDeletePrivate = async (id: string, name: string) => {
    try {
      await invoke("delete_custom_blaze_app", { id });
      setConfirmDeleteId(null);
      await onRefresh(false);
      onToast("ok", `Removed "${name}" from private app list.`);
    } catch (e) {
      onToast("err", String(e));
    }
  };

  return (
    <>
      <div className="page-header">
        <div>
          <h2>Blaze Apps</h2>
          <p>
            One-click install for Blaze watch apps and your private local <code>.uapp</code> list.
          </p>
        </div>
        <div className="row" style={{ gap: 8, flexShrink: 0, flexWrap: "nowrap" }}>
          <button
            type="button"
            className="btn"
            disabled={checkingUpdates}
            onClick={() => void onRefresh(true)}
          >
            <RefreshCw size={14} className={checkingUpdates ? "spin" : ""} />{" "}
            {checkingUpdates ? "Checking..." : "Check Updates"}
          </button>
          <button
            type="button"
            className="btn primary"
            onClick={() => {
              setDraft(emptyDraft());
              setEditingBuiltin(false);
              setShowForm((v) => !v);
            }}
          >
            <Plus size={14} /> Add Private App
          </button>
        </div>
      </div>

      {showForm && (
        <div className="card" style={{ display: "flex", flexDirection: "column", gap: 12 }}>
          <div className="row" style={{ justifyContent: "space-between" }}>
            <strong>
              {editingBuiltin
                ? `Configure Local Path: ${draft.name}`
                : draft.id
                ? `Edit Private App: ${draft.name}`
                : "Add Private App"}
            </strong>
            {customPath && (
              <span className="muted" style={{ fontSize: 11 }}>
                Stored in <code>{customPath}</code>
              </span>
            )}
          </div>
          <div className="grid-2" style={{ gap: 10 }}>
            <label className="field">
              <span>Name</span>
              <input
                className="inline-input"
                value={draft.name}
                disabled={editingBuiltin}
                placeholder="e.g. My Watch App"
                onChange={(e) => setDraft((p) => ({ ...p, name: e.target.value }))}
              />
            </label>
            <label className="field">
              <span>Watch Folder (/Apps/&lt;folder&gt;/)</span>
              <input
                className="inline-input"
                value={draft.watch_folder}
                disabled={editingBuiltin}
                placeholder="e.g. BlazeRun"
                onChange={(e) => setDraft((p) => ({ ...p, watch_folder: e.target.value }))}
              />
            </label>
            <label className="field">
              <span>App ID (16-hex)</span>
              <input
                className="inline-input tabular"
                value={draft.app_id}
                disabled={editingBuiltin}
                placeholder="C50AB15D9FDC197B"
                onChange={(e) => setDraft((p) => ({ ...p, app_id: e.target.value }))}
              />
            </label>
            <label className="field">
              <span>Type</span>
              <select
                className="inline-input"
                value={draft.app_type}
                disabled={editingBuiltin}
                onChange={(e) => setDraft((p) => ({ ...p, app_type: e.target.value }))}
              >
                <option value="Activity">Activity</option>
                <option value="Utility">Utility</option>
                <option value="Clockface">Clockface</option>
                <option value="Glance">Glance</option>
              </select>
            </label>
          </div>
          <label className="field">
            <span>Description</span>
            <input
              className="inline-input"
              value={draft.description}
              disabled={editingBuiltin}
              placeholder="Short description shown in Blaze"
              onChange={(e) => setDraft((p) => ({ ...p, description: e.target.value }))}
            />
          </label>
          <div className="field">
            <span>Local .uapp File or Output Folder (optional)</span>
            <div className="row" style={{ gap: 8 }}>
              <input
                className="inline-input"
                style={{ flex: 1 }}
                value={draft.local_uapp_path ?? ""}
                placeholder="/path/to/Output or App.uapp"
                onChange={(e) =>
                  setDraft((p) => ({ ...p, local_uapp_path: e.target.value || null }))
                }
              />
              <button
                type="button"
                className="btn sm"
                onClick={() => void handlePickLocalPath(false)}
              >
                Pick File
              </button>
              <button
                type="button"
                className="btn sm"
                onClick={() => void handlePickLocalPath(true)}
              >
                <FolderOpen size={13} /> Folder
              </button>
            </div>
          </div>
          <label className="field">
            <span>GitHub Repo for Releases (optional, owner/repo)</span>
            <input
              className="inline-input"
              value={draft.github_repo ?? ""}
              placeholder="e.g. glasspear/blaze-run"
              onChange={(e) => setDraft((p) => ({ ...p, github_repo: e.target.value || null }))}
            />
          </label>
          <div className="row" style={{ justifyContent: "flex-end", gap: 8 }}>
            <button
              type="button"
              className="btn sm"
              onClick={() => {
                setShowForm(false);
                setDraft(emptyDraft());
                setEditingBuiltin(false);
              }}
            >
              Cancel
            </button>
            <button type="button" className="btn primary sm" onClick={() => void handleSaveDraft()}>
              Save App
            </button>
          </div>
        </div>
      )}

      <div style={{ display: "flex", flexDirection: "column", gap: 12 }}>
        {apps.map((app) => {
          const isSelected = selectedAppId === app.entry.id;
          const isInstalling = installingId === app.entry.id;
          const hasInstallSource = app.available_source !== "none";
          const actionLabel =
            app.status === "update_available"
              ? "Update"
              : app.status === "installed"
              ? "Reinstall"
              : "Install";

          return (
            <div
              key={app.entry.id}
              className="card"
              style={{
                borderColor: isSelected ? "var(--accent)" : undefined,
                display: "flex",
                flexDirection: "column",
                gap: 10,
              }}
              onClick={() => onSelectApp(app.entry.id)}
            >
              <div
                className="row"
                style={{ justifyContent: "space-between", alignItems: "flex-start", gap: 12 }}
              >
                <div style={{ display: "flex", flexDirection: "column", gap: 4 }}>
                  <div className="row" style={{ gap: 8, flexWrap: "wrap" }}>
                    <Package size={16} />
                    <strong style={{ fontSize: 15 }}>{app.entry.name}</strong>
                    <span className="pill">{app.entry.app_type}</span>
                    {app.entry.is_private && <span className="pill accent">Private</span>}
                    {statusPill(app)}
                  </div>
                  <p className="muted" style={{ margin: 0, fontSize: 13 }}>
                    {app.entry.description || "Custom UNA Watch application."}
                  </p>
                  <div className="muted tabular" style={{ fontSize: 12 }}>
                    Folder: <code>/Apps/{app.entry.watch_folder}/</code>
                    {app.entry.app_id ? ` · ID: ${app.entry.app_id}` : ""}
                    {app.installed_file ? ` · Installed: ${app.installed_file}` : ""}
                    {app.available_source === "local"
                      ? ` · Source: Local (${app.available_file ?? ".uapp"})`
                      : app.available_source === "github"
                      ? ` · Source: GitHub (${app.available_file ?? "release"})`
                      : ""}
                  </div>
                </div>

                <div className="row" style={{ gap: 6, flexShrink: 0, flexWrap: "nowrap" }}>
                  <button
                    type="button"
                    className={`btn sm ${app.status === "installed" ? "" : "primary"}`}
                    disabled={!watchConnected || isInstalling || !hasInstallSource}
                    title={
                      !watchConnected
                        ? "Connect watch first"
                        : !hasInstallSource
                        ? "No local .uapp or GitHub release found — click Check Updates or Pick .uapp"
                        : `${actionLabel} ${app.entry.name}`
                    }
                    onClick={(e) => {
                      e.stopPropagation();
                      void handleInstall(app);
                    }}
                  >
                    {isInstalling ? (
                      <RefreshCw size={13} className="spin" />
                    ) : app.status === "installed" ? (
                      <CheckCircle2 size={13} />
                    ) : (
                      <Download size={13} />
                    )}
                    {isInstalling ? "Installing..." : actionLabel}
                  </button>
                  <button
                    type="button"
                    className="btn sm"
                    disabled={!watchConnected || isInstalling}
                    onClick={(e) => {
                      e.stopPropagation();
                      void handlePickAndInstall(app);
                    }}
                  >
                    Pick .uapp
                  </button>
                  <button
                    type="button"
                    className="btn sm"
                    title="Configure local .uapp path or edit"
                    onClick={(e) => {
                      e.stopPropagation();
                      handleEdit(app.entry);
                    }}
                  >
                    <Pencil size={13} />
                  </button>
                  {app.entry.is_private &&
                    (confirmDeleteId === app.entry.id ? (
                      <>
                        <button
                          type="button"
                          className="btn sm"
                          style={{ borderColor: "var(--err)", color: "var(--err-text)" }}
                          onClick={(e) => {
                            e.stopPropagation();
                            void handleDeletePrivate(app.entry.id, app.entry.name);
                          }}
                        >
                          Remove
                        </button>
                        <button
                          type="button"
                          className="btn sm"
                          onClick={(e) => {
                            e.stopPropagation();
                            setConfirmDeleteId(null);
                          }}
                        >
                          Cancel
                        </button>
                      </>
                    ) : (
                      <button
                        type="button"
                        className="btn sm"
                        onClick={(e) => {
                          e.stopPropagation();
                          setConfirmDeleteId(app.entry.id);
                        }}
                      >
                        <Trash2 size={13} />
                      </button>
                    ))}
                </div>
              </div>
            </div>
          );
        })}
      </div>

      {customPath && (
        <div className="muted" style={{ fontSize: 12 }}>
          Private apps are stored locally in <code>{customPath}</code> and never checked into git.
        </div>
      )}
    </>
  );
}
