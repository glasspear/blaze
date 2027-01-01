//! Atomic, owner-only (`0600` on Unix) local credential store shared between Blaze desktop & CLI.
//! Avoids macOS Login Keychain prompts caused by ad-hoc signed local builds having unstable CDHashes.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use directories::ProjectDirs;
use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::providers::SmashrunTokens;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct SecretsPayload {
    #[serde(default)]
    intervals_api_key: Option<String>,
    #[serde(default)]
    smashrun_client_secret: Option<String>,
    #[serde(default)]
    smashrun_tokens: Option<SmashrunTokens>,
    #[serde(default)]
    trainasone_ics_url: Option<String>,
    #[serde(default)]
    phone_bridge_token: Option<String>,
}

pub struct SecretStore {
    path: PathBuf,
}

impl SecretStore {
    pub fn open_default() -> Result<Self> {
        let dir = ProjectDirs::from("app", "blaze", "Blaze")
            .map(|p| p.data_dir().to_path_buf())
            .unwrap_or_else(|| PathBuf::from(".blaze-data"));
        Self::open_at(dir)
    }

    pub fn open_at(data_dir: PathBuf) -> Result<Self> {
        fs::create_dir_all(&data_dir)?;
        Ok(Self {
            path: data_dir.join("secrets.json"),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn load(&self) -> SecretsPayload {
        let Ok(bytes) = fs::read(&self.path) else {
            return SecretsPayload::default();
        };
        serde_json::from_slice(&bytes).unwrap_or_default()
    }

    fn save(&self, payload: &SecretsPayload) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_vec_pretty(payload)?;
        let tmp_path = self.path.with_extension("json.tmp");

        let mut opts = OpenOptions::new();
        opts.create(true).write(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }

        let mut file = opts.open(&tmp_path)?;
        file.write_all(&json)?;
        file.sync_all()?;
        drop(file);

        fs::rename(&tmp_path, &self.path)?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&self.path, fs::Permissions::from_mode(0o600));
        }

        Ok(())
    }

    pub fn get_intervals_api_key(&self) -> Option<String> {
        self.load()
            .intervals_api_key
            .filter(|s| !s.trim().is_empty())
    }

    pub fn set_intervals_api_key(&self, key: &str) -> Result<()> {
        let mut data = self.load();
        let trimmed = key.trim();
        data.intervals_api_key = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        };
        self.save(&data)
    }

    pub fn clear_intervals_api_key(&self) -> Result<()> {
        let mut data = self.load();
        data.intervals_api_key = None;
        self.save(&data)
    }

    pub fn get_smashrun_client_secret(&self) -> Option<String> {
        self.load()
            .smashrun_client_secret
            .filter(|s| !s.trim().is_empty())
    }

    pub fn set_smashrun_client_secret(&self, secret: &str) -> Result<()> {
        let mut data = self.load();
        let trimmed = secret.trim();
        data.smashrun_client_secret = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        };
        self.save(&data)
    }

    pub fn get_smashrun_tokens(&self) -> Option<SmashrunTokens> {
        self.load().smashrun_tokens
    }

    pub fn set_smashrun_tokens(&self, tokens: &SmashrunTokens) -> Result<()> {
        let mut data = self.load();
        data.smashrun_tokens = Some(tokens.clone());
        self.save(&data)
    }

    pub fn clear_smashrun_tokens(&self) -> Result<()> {
        let mut data = self.load();
        data.smashrun_tokens = None;
        self.save(&data)
    }

    pub fn get_trainasone_ics_url(&self) -> Option<String> {
        self.load()
            .trainasone_ics_url
            .filter(|s| !s.trim().is_empty())
    }

    pub fn set_trainasone_ics_url(&self, url: &str) -> Result<()> {
        let mut data = self.load();
        let trimmed = url.trim();
        data.trainasone_ics_url = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        };
        self.save(&data)
    }

    pub fn clear_trainasone_ics_url(&self) -> Result<()> {
        let mut data = self.load();
        data.trainasone_ics_url = None;
        self.save(&data)
    }

    pub fn get_phone_bridge_token(&self) -> Option<String> {
        self.load()
            .phone_bridge_token
            .filter(|s| !s.trim().is_empty())
    }

    pub fn set_phone_bridge_token(&self, token: &str) -> Result<()> {
        let mut data = self.load();
        let trimmed = token.trim();
        data.phone_bridge_token = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        };
        self.save(&data)
    }

    pub fn clear_phone_bridge_token(&self) -> Result<()> {
        let mut data = self.load();
        data.phone_bridge_token = None;
        self.save(&data)
    }
}
