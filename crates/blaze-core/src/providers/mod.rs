pub mod intervals;
pub mod smashrun;
pub mod trainasone;

use async_trait::async_trait;
use chrono::NaiveDate;
use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::fit::model::WorkoutProgram;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlannedWorkout {
    pub provider_id: String,
    pub external_event_id: String,
    pub date: Option<NaiveDate>,
    pub name: String,
    pub description: String,
    pub sport: String,
    pub program: WorkoutProgram,
    pub raw_fit: Option<Vec<u8>>,
    pub degraded_notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UploadResult {
    pub remote_id: String,
    pub already_existed: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderAccount {
    pub id: String,
    pub name: String,
}

/// Pluggable training platform interface (Intervals.icu in P0, TrainAsONE in P1).
#[async_trait]
pub trait TrainingProvider: Send + Sync {
    fn id(&self) -> &'static str;
    fn display_name(&self) -> &'static str;
    async fn test_connection(&self) -> Result<ProviderAccount>;
    async fn fetch_planned_workouts(
        &self,
        oldest: NaiveDate,
        newest: NaiveDate,
    ) -> Result<Vec<PlannedWorkout>>;
    async fn upload_activity(
        &self,
        fit_bytes: &[u8],
        filename: &str,
        external_id: &str,
        name: &str,
    ) -> Result<UploadResult>;
}

pub use intervals::{IntervalsProvider, PastActivitiesBatch, RemoteActivitySummary};
pub use smashrun::{
    build_authorize_url, exchange_code_for_tokens, is_smashrun_supported_sport, open_external_url,
    open_smashrun_explorer, parse_oauth_callback_request, parse_smashrun_activity_detail,
    pull_smashrun_activities, refresh_smashrun_tokens, run_browser_oauth_flow,
    smashrun_redirect_uri, SmashrunProvider, SmashrunPullReport, SmashrunTokens,
    DEFAULT_REDIRECT_PORT, SMASHRUN_EXPLORER_URL,
};
pub use trainasone::{normalize_trainasone_url, parse_ics_workouts, TrainAsOneProvider};
