//! Pluggable remote route provider interface (mirrors `TrainingProvider`).
//!
//! Implement `RouteProvider` to add remote route services (e.g., RideWithGPS,
//! Strava Routes, Komoot, or a future RunGo API). Everything downstream of
//! `ParsedRoute` — Overpass OSM corridor clipping, cue synthesis, `.uroute`
//! compilation, SQLite caching, and USB/BLE watch sync — is shared.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::routes::model::ParsedRoute;

/// Summary row returned when listing routes from a remote provider.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteRouteSummary {
    pub external_id: String,
    pub name: String,
    pub distance_m: f64,
    pub ascent_m: Option<f64>,
    pub updated_at: Option<String>,
    pub has_cues: bool,
}

#[async_trait]
pub trait RouteProvider: Send + Sync {
    /// Stable provider identifier (e.g. `"ridewithgps"`, `"komoot"`, `"strava"`).
    fn id(&self) -> &'static str;

    /// Human-readable display name shown in the Blaze UI.
    fn display_name(&self) -> &'static str;

    /// Verify credentials and return a short account label or status message.
    async fn test_connection(&self) -> Result<String>;

    /// List available routes in the user's account.
    async fn list_routes(&self) -> Result<Vec<RemoteRouteSummary>>;

    /// Download and parse a single remote route into Blaze's unified `ParsedRoute`.
    async fn fetch_route(&self, external_id: &str) -> Result<ParsedRoute>;
}
