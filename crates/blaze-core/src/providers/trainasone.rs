//! TrainAsONE provider stub (scheduled for P1).

use async_trait::async_trait;
use chrono::NaiveDate;

use crate::error::{BlazeError, Result};
use crate::providers::{PlannedWorkout, ProviderAccount, TrainingProvider, UploadResult};

pub struct TrainAsOneProvider;

impl TrainAsOneProvider {
    pub fn new() -> Self {
        Self
    }
}

impl Default for TrainAsOneProvider {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl TrainingProvider for TrainAsOneProvider {
    fn id(&self) -> &'static str {
        "trainasone"
    }

    fn display_name(&self) -> &'static str {
        "TrainAsONE"
    }

    async fn test_connection(&self) -> Result<ProviderAccount> {
        Err(BlazeError::NotImplemented(
            "TrainAsONE sync is planned for P1".into(),
        ))
    }

    async fn fetch_planned_workouts(
        &self,
        _oldest: NaiveDate,
        _newest: NaiveDate,
    ) -> Result<Vec<PlannedWorkout>> {
        Err(BlazeError::NotImplemented(
            "TrainAsONE sync is planned for P1".into(),
        ))
    }

    async fn upload_activity(
        &self,
        _fit_bytes: &[u8],
        _filename: &str,
        _external_id: &str,
        _name: &str,
    ) -> Result<UploadResult> {
        Err(BlazeError::NotImplemented(
            "TrainAsONE sync is planned for P1".into(),
        ))
    }
}
