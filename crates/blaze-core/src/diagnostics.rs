//! Sanitized system diagnostics and GitHub feedback URL builder.
//!
//! Strictly excludes secrets, API keys, tokens, athlete IDs, usernames,
//! local filesystem paths, and individual activity names.

use serde::Serialize;

use crate::error::{BlazeError, Result};

pub const BLAZE_NEW_ISSUE_URL: &str = "https://github.com/glasspear/blaze/issues/new";

#[derive(Debug, Clone, Serialize)]
pub struct DiagnosticsSnapshot {
    pub blaze_version: String,
    pub os: String,
    pub arch: String,
    pub update_channel: String,
    pub transport_mode: String,
    pub usb_serial_detected: bool,
    pub watch_firmware: Option<String>,
    pub bridge_protocol_version: Option<u32>,
    pub connected_providers: Vec<String>,
    pub enabled_plugins: Vec<String>,
    pub units: String,
    pub activity_count: usize,
    pub route_count: usize,
    pub routine_count: usize,
    pub wellness_day_count: usize,
    pub watch_app_count: usize,
    pub pending_sync_count: usize,
}

impl DiagnosticsSnapshot {
    pub fn to_markdown(&self) -> String {
        let fw = self.watch_firmware.as_deref().unwrap_or("unknown");
        let bridge_proto = self
            .bridge_protocol_version
            .map(|v| format!("v{v}"))
            .unwrap_or_else(|| "n/a".into());
        let providers = if self.connected_providers.is_empty() {
            "none".to_string()
        } else {
            self.connected_providers.join(", ")
        };
        let plugins = if self.enabled_plugins.is_empty() {
            "none".to_string()
        } else {
            self.enabled_plugins.join(", ")
        };
        let serial = if self.usb_serial_detected {
            "yes"
        } else {
            "no"
        };

        format!(
            "### Blaze Diagnostics (Sanitized)\n\
             - Blaze version: {} ({} channel)\n\
             - OS / Arch: {} / {}\n\
             - Watch transport: {}\n\
             - USB serial detected: {}\n\
             - Watch firmware: {}\n\
             - Phone Bridge protocol: {}\n\
             - Connected providers: {}\n\
             - Enabled plugins: {}\n\
             - Units: {}\n\
             - Archive counts: {} activities, {} routes, {} routines, {} wellness days, {} watch apps, {} pending sync",
            self.blaze_version,
            self.update_channel,
            self.os,
            self.arch,
            self.transport_mode,
            serial,
            fw,
            bridge_proto,
            providers,
            plugins,
            self.units,
            self.activity_count,
            self.route_count,
            self.routine_count,
            self.wellness_day_count,
            self.watch_app_count,
            self.pending_sync_count,
        )
    }
}

pub fn build_github_issue_url(kind: &str, snap: &DiagnosticsSnapshot) -> Result<String> {
    let (label, title, prompt) = match kind {
        "bug" => (
            "bug",
            "[bug] ",
            "### What happened?\n\n\n### Steps to reproduce\n1. \n2. \n\n",
        ),
        "feature" => (
            "enhancement",
            "[feature] ",
            "### Idea / Problem\n\n\n### Suggested behavior\n\n\n",
        ),
        other => {
            return Err(BlazeError::Provider {
                provider: "feedback".into(),
                message: format!("Unsupported feedback kind: {other}"),
            });
        }
    };

    let body = format!("{prompt}{}", snap.to_markdown());
    let mut url = reqwest::Url::parse(BLAZE_NEW_ISSUE_URL).map_err(|e| BlazeError::Provider {
        provider: "feedback".into(),
        message: format!("Invalid GitHub issue URL: {e}"),
    })?;
    url.query_pairs_mut()
        .append_pair("labels", label)
        .append_pair("title", title)
        .append_pair("body", &body);
    Ok(url.into())
}

/// Opens an allowlisted GitHub new-issue URL for `glasspear/blaze` in the default browser.
pub fn open_github_issue_url(url: &str) -> Result<()> {
    if !url.starts_with(BLAZE_NEW_ISSUE_URL) {
        return Err(BlazeError::Provider {
            provider: "feedback".into(),
            message: "Refusing to open non-allowlisted feedback URL.".into(),
        });
    }
    open::that(url).map_err(|e| BlazeError::Provider {
        provider: "feedback".into(),
        message: format!("Could not open browser: {e}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_snapshot() -> DiagnosticsSnapshot {
        DiagnosticsSnapshot {
            blaze_version: "0.3.0-beta-1".into(),
            os: "linux".into(),
            arch: "x86_64".into(),
            update_channel: "beta".into(),
            transport_mode: "USB Mass Storage".into(),
            usb_serial_detected: true,
            watch_firmware: Some("1.9.0".into()),
            bridge_protocol_version: Some(5),
            connected_providers: vec!["Intervals.icu".into(), "Smashrun".into()],
            enabled_plugins: vec!["weather-wear".into()],
            units: "km".into(),
            activity_count: 120,
            route_count: 4,
            routine_count: 3,
            wellness_day_count: 45,
            watch_app_count: 2,
            pending_sync_count: 1,
        }
    }

    #[test]
    fn markdown_contains_expected_fields_and_no_paths() {
        let md = sample_snapshot().to_markdown();
        assert!(md.contains("0.3.0-beta-1"));
        assert!(md.contains("linux / x86_64"));
        assert!(md.contains("USB Mass Storage"));
        assert!(md.contains("1.9.0"));
        assert!(md.contains("Intervals.icu, Smashrun"));
        assert!(md.contains("weather-wear"));
        assert!(md.contains("120 activities"));
        let mac_prefix = ["/", "Users", "/"].concat();
        assert!(!md.contains(&mac_prefix));
        assert!(!md.contains("/home/"));
        assert!(!md.contains("api_key"));
        assert!(!md.contains("secret"));
    }

    #[test]
    fn builds_valid_bug_and_feature_urls() {
        let snap = sample_snapshot();

        let bug_url = build_github_issue_url("bug", &snap).unwrap();
        assert!(bug_url.starts_with(BLAZE_NEW_ISSUE_URL));
        let parsed_bug = reqwest::Url::parse(&bug_url).unwrap();
        let pairs: std::collections::HashMap<_, _> =
            parsed_bug.query_pairs().into_owned().collect();
        assert_eq!(pairs.get("labels").map(String::as_str), Some("bug"));
        assert_eq!(pairs.get("title").map(String::as_str), Some("[bug] "));
        assert!(pairs
            .get("body")
            .is_some_and(|b| b.contains("Blaze Diagnostics (Sanitized)")));

        let feat_url = build_github_issue_url("feature", &snap).unwrap();
        let parsed_feat = reqwest::Url::parse(&feat_url).unwrap();
        let fpairs: std::collections::HashMap<_, _> =
            parsed_feat.query_pairs().into_owned().collect();
        assert_eq!(
            fpairs.get("labels").map(String::as_str),
            Some("enhancement")
        );
        assert_eq!(fpairs.get("title").map(String::as_str), Some("[feature] "));
    }

    #[test]
    fn rejects_unknown_kind_and_non_allowlisted_url() {
        let snap = sample_snapshot();
        assert!(build_github_issue_url("other", &snap).is_err());
        assert!(open_github_issue_url("https://example.com/evil").is_err());
    }
}
