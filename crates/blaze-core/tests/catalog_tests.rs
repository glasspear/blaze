use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use blaze_core::apps::{
    builtin_catalog, delete_custom_app, inspect_catalog, load_merged_catalog, parse_uapp_version,
    upsert_custom_app, write_uapp_to_transport, AppCatalogEntry,
};
use blaze_core::routes::{ParsedRoute, RemoteRouteSummary, RouteProvider};
use blaze_core::transport::{TransportKind, WatchEntry, WatchTransport};
use blaze_core::{BlazeError, Result};
use crc32fast::Hasher;

#[derive(Default)]
struct MockTransport {
    files: Arc<Mutex<HashMap<String, Vec<u8>>>>,
}

impl WatchTransport for MockTransport {
    fn kind(&self) -> TransportKind {
        TransportKind::UsbMassStorage
    }
    fn list_dir(&self, abs_path: &str) -> Result<Vec<WatchEntry>> {
        let prefix = format!("{}/", abs_path.trim_end_matches('/'));
        let guard = self
            .files
            .lock()
            .map_err(|e| BlazeError::Command(e.to_string()))?;
        let mut out = Vec::new();
        for (path, data) in guard.iter() {
            if let Some(rest) = path.strip_prefix(&prefix) {
                if !rest.contains('/') {
                    out.push(WatchEntry {
                        name: rest.to_string(),
                        path: path.clone(),
                        is_dir: false,
                        size: data.len() as u64,
                        modified_ns: None,
                    });
                }
            }
        }
        Ok(out)
    }
    fn read_file(&self, abs_path: &str) -> Result<Vec<u8>> {
        self.files
            .lock()
            .map_err(|e| BlazeError::Command(e.to_string()))?
            .get(abs_path)
            .cloned()
            .ok_or_else(|| BlazeError::NotFound(abs_path.to_string()))
    }
    fn write_file(&self, abs_path: &str, data: &[u8]) -> Result<()> {
        self.files
            .lock()
            .map_err(|e| BlazeError::Command(e.to_string()))?
            .insert(abs_path.to_string(), data.to_vec());
        Ok(())
    }
    fn delete_file(&self, abs_path: &str) -> Result<()> {
        self.files
            .lock()
            .map_err(|e| BlazeError::Command(e.to_string()))?
            .remove(abs_path)
            .ok_or_else(|| BlazeError::NotFound(abs_path.to_string()))?;
        Ok(())
    }
    fn mkdir_all(&self, _abs_path: &str) -> Result<()> {
        Ok(())
    }
    fn digest_crc32(&self, abs_path: &str) -> Result<(u64, u32)> {
        let data = self.read_file(abs_path)?;
        let mut h = Hasher::new();
        h.update(&data);
        Ok((data.len() as u64, h.finalize()))
    }
}

fn make_fake_uapp(payload: &[u8]) -> Vec<u8> {
    let mut out = payload.to_vec();
    let crc = crc32fast::hash(payload);
    out.extend_from_slice(&crc.to_le_bytes());
    out
}

#[test]
fn builtin_catalog_contains_blaze_run_and_merges_private_apps() {
    let builtins = builtin_catalog();
    assert_eq!(builtins.len(), 3);
    assert_eq!(builtins[0].name, "Blaze Run");
    assert_eq!(builtins[0].app_id, "C50AB15D9FDC197B");
    assert!(!builtins[0].is_private);
    assert_eq!(builtins[1].name, "Blaze Workout");
    assert_eq!(builtins[1].app_id, "354103FD0F33AA9C");
    assert!(!builtins[1].is_private);
    assert_eq!(builtins[2].name, "Blaze Sundial");
    assert_eq!(builtins[2].app_id, "496A28ADB1C8A978");
    assert!(!builtins[2].is_private);

    let tmp = tempfile::tempdir().unwrap();
    let merged = upsert_custom_app(
        tmp.path(),
        AppCatalogEntry {
            id: "my-private-app".into(),
            name: "Private Tool".into(),
            app_id: "0123456789ABCDEF".into(),
            watch_folder: "PrivateTool".into(),
            app_type: "Utility".into(),
            description: "Local only".into(),
            github_repo: None,
            asset_prefix: None,
            local_uapp_path: None,
            is_private: true,
        },
    )
    .unwrap();
    assert_eq!(merged.len(), 4);
    assert!(merged[3].is_private);

    let after_del = delete_custom_app(tmp.path(), "my-private-app").unwrap();
    assert_eq!(after_del.len(), 3);
    assert_eq!(load_merged_catalog(tmp.path()).unwrap().len(), 3);
    assert_eq!(
        parse_uapp_version("BlazeRun_1.2.3.uapp").as_deref(),
        Some("1.2.3")
    );
}

#[tokio::test]
async fn inspect_and_install_preserves_runtime_files_and_detects_updates() {
    let tmp = tempfile::tempdir().unwrap();
    let uapp_v1 = make_fake_uapp(b"BLAZE_RUN_V1_BINARY");
    let uapp_v2 = make_fake_uapp(b"BLAZE_RUN_V2_BINARY");
    let v1_path = tmp.path().join("BlazeRun_1.0.0.uapp");
    std::fs::write(&v1_path, &uapp_v1).unwrap();

    // Override local path for built-in blaze-run.
    let mut entry = builtin_catalog().remove(0);
    entry.local_uapp_path = Some(v1_path.to_string_lossy().to_string());
    upsert_custom_app(tmp.path(), entry).unwrap();

    let tr = MockTransport::default();
    // Seed an existing runtime config file that MUST survive updates.
    tr.write_file("/Apps/BlazeRun/settings.json", b"{\"sounds_en\":false}")
        .unwrap();

    let s0 = inspect_catalog(tmp.path(), Some(&tr), false).await;
    assert_eq!(s0[0].status, "not_installed");

    // Install v1.
    let res = write_uapp_to_transport(&tr, "BlazeRun", "BlazeRun_1.0.0.uapp", &uapp_v1).unwrap();
    assert_eq!(res.dest_path, "/Apps/BlazeRun/BlazeRun_1.0.0.uapp");
    assert!(tr.read_file("/Apps/BlazeRun/settings.json").is_ok());

    let s1 = inspect_catalog(tmp.path(), Some(&tr), false).await;
    assert_eq!(s1[0].status, "installed");
    assert_eq!(s1[0].installed_version.as_deref(), Some("1.0.0"));

    // Replace local file with v2 -> status becomes update_available.
    std::fs::write(&v1_path, &uapp_v2).unwrap();
    let s2 = inspect_catalog(tmp.path(), Some(&tr), false).await;
    assert_eq!(s2[0].status, "update_available");

    // Install v2 -> stale v1 deleted, runtime settings preserved.
    write_uapp_to_transport(&tr, "BlazeRun", "BlazeRun_2.0.0.uapp", &uapp_v2).unwrap();
    assert!(tr.read_file("/Apps/BlazeRun/BlazeRun_1.0.0.uapp").is_err());
    assert!(tr.read_file("/Apps/BlazeRun/BlazeRun_2.0.0.uapp").is_ok());
    assert!(tr.read_file("/Apps/BlazeRun/settings.json").is_ok());
}

struct MockRouteProvider;

#[async_trait]
impl RouteProvider for MockRouteProvider {
    fn id(&self) -> &'static str {
        "mock"
    }
    fn display_name(&self) -> &'static str {
        "Mock Routes"
    }
    async fn test_connection(&self) -> Result<String> {
        Ok("ok".into())
    }
    async fn list_routes(&self) -> Result<Vec<RemoteRouteSummary>> {
        Ok(vec![RemoteRouteSummary {
            external_id: "r1".into(),
            name: "Loop".into(),
            distance_m: 5000.0,
            ascent_m: Some(120.0),
            updated_at: None,
            has_cues: true,
        }])
    }
    async fn fetch_route(&self, _external_id: &str) -> Result<ParsedRoute> {
        Err(BlazeError::NotImplemented("mock".into()))
    }
}

#[tokio::test]
async fn route_provider_trait_is_pluggable() {
    let prov = MockRouteProvider;
    assert_eq!(prov.id(), "mock");
    assert_eq!(prov.test_connection().await.unwrap(), "ok");
    let list = prov.list_routes().await.unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].name, "Loop");
}
