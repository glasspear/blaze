//! TrainAsONE Calendar Feed (`.ics` / `webcal://`) provider.
//!
//! TrainAsONE does not currently expose a public direct REST API for individual users.
//! This provider pulls planned workouts from the user's personal `.ics` / `webcal://`
//! calendar feed URL and converts workout descriptions into UNA Watch FIT steps.

use std::time::Duration;

use async_trait::async_trait;
use chrono::{Local, NaiveDate, NaiveDateTime};

use crate::error::{BlazeError, Result};
use crate::fit::model::{
    truncate_utf8_bytes, FitSport, FitSubSport, StepEnd, StepIntensity, StepTarget, WorkoutProgram,
    WorkoutStep, MAX_DESC_BYTES, MAX_NAME_BYTES, MAX_STEP_NAME_BYTES, MAX_WORKOUT_STEPS,
};
use crate::providers::{PlannedWorkout, ProviderAccount, TrainingProvider, UploadResult};

const MAX_ICS_BYTES: usize = 4 * 1024 * 1024;

/// Normalize a TrainAsONE calendar feed URL (`webcal://` -> `https://`) and validate scheme.
pub fn normalize_trainasone_url(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(BlazeError::Provider {
            provider: "trainasone".into(),
            message: "Calendar feed URL cannot be empty.".into(),
        });
    }
    let normalized = if let Some(rest) = trimmed
        .strip_prefix("webcal://")
        .or_else(|| trimmed.strip_prefix("WEBCAL://"))
    {
        format!("https://{rest}")
    } else {
        trimmed.to_string()
    };

    let lower = normalized.to_ascii_lowercase();
    let is_local_http =
        lower.starts_with("http://127.0.0.1") || lower.starts_with("http://localhost");
    if !lower.starts_with("https://") && !is_local_http {
        return Err(BlazeError::Provider {
            provider: "trainasone".into(),
            message: "Calendar feed URL must start with webcal:// or https://.".into(),
        });
    }
    Ok(normalized)
}

fn unfold_ics_lines(raw: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for line in raw.replace("\r\n", "\n").split('\n') {
        if let Some(cont) = line.strip_prefix(' ').or_else(|| line.strip_prefix('\t')) {
            if let Some(last) = lines.last_mut() {
                last.push_str(cont);
                continue;
            }
        }
        lines.push(line.to_string());
    }
    lines
}

fn unescape_ics_text(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            match chars.next() {
                Some('n') | Some('N') => out.push('\n'),
                Some(',') => out.push(','),
                Some(';') => out.push(';'),
                Some('\\') => out.push('\\'),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn parse_ics_date_value(val: &str) -> Option<(NaiveDate, Option<NaiveDateTime>)> {
    let v = val.trim();
    if v.len() >= 15 {
        let stripped = v.trim_end_matches('Z');
        if let Ok(dt) = NaiveDateTime::parse_from_str(stripped, "%Y%m%dT%H%M%S") {
            return Some((dt.date(), Some(dt)));
        }
    }
    if v.len() >= 8 {
        if let Ok(d) = NaiveDate::parse_from_str(&v[..8], "%Y%m%d") {
            return Some((d, None));
        }
    }
    None
}

fn detect_intensity(lower: &str) -> StepIntensity {
    if lower.contains("warm up") || lower.contains("warm-up") || lower.contains("warmup") {
        StepIntensity::Warmup
    } else if lower.contains("cool down")
        || lower.contains("cool-down")
        || lower.contains("cooldown")
    {
        StepIntensity::Cooldown
    } else if lower.contains("standing") || lower.contains("rest") || lower.contains("stop") {
        StepIntensity::Rest
    } else if lower.contains("recovery") || lower.contains("walk") || lower.contains("jog") {
        StepIntensity::Recovery
    } else {
        StepIntensity::Active
    }
}

fn parse_clock_hms(token: &str) -> Option<u32> {
    let parts: Vec<&str> = token.split(':').collect();
    if parts.len() == 3 {
        let h: u32 = parts[0].parse().ok()?;
        let m: u32 = parts[1].parse().ok()?;
        let s: u32 = parts[2].parse().ok()?;
        Some((h * 3600 + m * 60 + s) * 1000)
    } else if parts.len() == 2 {
        let m: u32 = parts[0].parse().ok()?;
        let s: u32 = parts[1].parse().ok()?;
        Some((m * 60 + s) * 1000)
    } else {
        None
    }
}

fn parse_duration_ms(lower: &str) -> Option<u32> {
    let tokens: Vec<&str> = lower
        .split(|c: char| c.is_whitespace() || c == ',' || c == ';' || c == '(' || c == ')')
        .filter(|t| !t.is_empty())
        .collect();

    let mut total_ms: u32 = 0;
    let mut found = false;

    let mut i = 0;
    while i < tokens.len() {
        let t = tokens[i];
        // hh:mm:ss format
        if t.contains(':') && !t.contains("/km") && !t.contains("/mi") {
            let clean = t.trim_matches(|c: char| !c.is_ascii_digit() && c != ':');
            if clean.matches(':').count() == 2 {
                if let Some(ms) = parse_clock_hms(clean) {
                    if ms > 0 {
                        return Some(ms);
                    }
                }
            }
        }
        // Combined token like "10m", "30s", "1h", "10min", "10mins"
        if let Some((num_part, unit_part)) = split_num_unit(t) {
            if let Ok(val) = num_part.parse::<f64>() {
                if val > 0.0 {
                    match unit_part {
                        "h" | "hr" | "hrs" | "hour" | "hours" => {
                            total_ms = total_ms.saturating_add((val * 3_600_000.0).round() as u32);
                            found = true;
                        }
                        "m" | "min" | "mins" | "minute" | "minutes" => {
                            // Guard against meters like "400 m" handled in distance parser
                            if val <= 180.0 {
                                total_ms = total_ms.saturating_add((val * 60_000.0).round() as u32);
                                found = true;
                            }
                        }
                        "s" | "sec" | "secs" | "second" | "seconds" => {
                            total_ms = total_ms.saturating_add((val * 1_000.0).round() as u32);
                            found = true;
                        }
                        _ => {}
                    }
                }
            }
        } else if let Ok(val) = t.parse::<f64>() {
            if val > 0.0 && i + 1 < tokens.len() {
                let next = tokens[i + 1].trim_end_matches('.');
                match next {
                    "h" | "hr" | "hrs" | "hour" | "hours" => {
                        total_ms = total_ms.saturating_add((val * 3_600_000.0).round() as u32);
                        found = true;
                        i += 1;
                    }
                    "min" | "mins" | "minute" | "minutes" => {
                        total_ms = total_ms.saturating_add((val * 60_000.0).round() as u32);
                        found = true;
                        i += 1;
                    }
                    "s" | "sec" | "secs" | "second" | "seconds" => {
                        total_ms = total_ms.saturating_add((val * 1_000.0).round() as u32);
                        found = true;
                        i += 1;
                    }
                    _ => {}
                }
            }
        }
        i += 1;
    }

    if found && total_ms > 0 {
        Some(total_ms)
    } else {
        None
    }
}

fn parse_distance_cm(lower: &str) -> Option<u32> {
    let tokens: Vec<&str> = lower
        .split(|c: char| c.is_whitespace() || c == ',' || c == ';' || c == '(' || c == ')')
        .filter(|t| !t.is_empty())
        .collect();

    let mut i = 0;
    while i < tokens.len() {
        let t = tokens[i];
        if let Some((num_part, unit_part)) = split_num_unit(t) {
            if let Ok(val) = num_part.parse::<f64>() {
                if val > 0.0 {
                    match unit_part {
                        "km" | "kms" | "kilometer" | "kilometers" | "kilometre" | "kilometres" => {
                            return Some((val * 100_000.0).round() as u32);
                        }
                        "mi" | "mile" | "miles" => {
                            return Some((val * 160_934.4).round() as u32);
                        }
                        "m" | "meter" | "meters" | "metre" | "metres" if val >= 50.0 => {
                            return Some((val * 100.0).round() as u32);
                        }
                        _ => {}
                    }
                }
            }
        } else if let Ok(val) = t.parse::<f64>() {
            if val > 0.0 && i + 1 < tokens.len() {
                let next = tokens[i + 1].trim_end_matches('.');
                match next {
                    "km" | "kms" | "kilometer" | "kilometers" | "kilometre" | "kilometres" => {
                        return Some((val * 100_000.0).round() as u32);
                    }
                    "mi" | "mile" | "miles" => {
                        return Some((val * 160_934.4).round() as u32);
                    }
                    "m" | "meter" | "meters" | "metre" | "metres" if val >= 50.0 => {
                        return Some((val * 100.0).round() as u32);
                    }
                    _ => {}
                }
            }
        }
        i += 1;
    }
    None
}

fn split_num_unit(tok: &str) -> Option<(&str, &str)> {
    let idx = tok.find(|c: char| !c.is_ascii_digit() && c != '.')?;
    if idx == 0 {
        return None;
    }
    let (num, unit) = tok.split_at(idx);
    let unit = unit.trim_end_matches('.');
    if unit.is_empty() || !unit.chars().all(|c| c.is_ascii_alphabetic()) {
        return None;
    }
    Some((num, unit))
}

fn parse_pace_target(lower: &str) -> Option<StepTarget> {
    let (unit_m, suffix) = if lower.contains("/km") {
        (1000.0f64, "/km")
    } else if lower.contains("/mi") {
        (1609.344f64, "/mi")
    } else {
        return None;
    };

    let idx = lower.find(suffix)?;
    let prefix = lower[..idx].trim_end();
    let token = prefix.split_whitespace().last().unwrap_or("");
    let (p1, p2) = if let Some((a, b)) = token.split_once('-') {
        (parse_clock_hms(a)? / 1000, parse_clock_hms(b)? / 1000)
    } else {
        let sec = parse_clock_hms(token)? / 1000;
        (sec.saturating_sub(10), sec.saturating_add(10))
    };
    if p1 == 0 || p2 == 0 {
        return None;
    }
    let fast_s = p1.min(p2) as f64;
    let slow_s = p1.max(p2) as f64;
    let low_mmps = ((unit_m / slow_s) * 1000.0).round() as u32;
    let high_mmps = ((unit_m / fast_s) * 1000.0).round() as u32;
    if low_mmps > 0 && high_mmps >= low_mmps {
        Some(StepTarget::SpeedMmps {
            low: low_mmps,
            high: high_mmps,
        })
    } else {
        None
    }
}

fn parse_hr_target(lower: &str) -> Option<StepTarget> {
    let idx = lower.find("bpm")?;
    let prefix = lower[..idx].trim_end();
    let token = prefix.split_whitespace().last().unwrap_or("");
    if let Some((a, b)) = token.split_once('-') {
        let lo: u16 = a.parse().ok()?;
        let hi: u16 = b.parse().ok()?;
        if lo >= 40 && hi >= lo && hi <= 230 {
            return Some(StepTarget::HeartRateBpm { low: lo, high: hi });
        }
    } else if let Ok(val) = token.parse::<u16>() {
        if (40..=230).contains(&val) {
            return Some(StepTarget::HeartRateBpm {
                low: val.saturating_sub(5),
                high: val.saturating_add(5),
            });
        }
    }
    None
}

fn parse_tao_workout_steps(
    summary: &str,
    description: &str,
    fallback_dur_ms: Option<u32>,
) -> (Vec<WorkoutStep>, bool, Vec<String>) {
    let mut steps = Vec::new();
    let mut degraded = false;
    let mut notes = Vec::new();

    for raw_line in description.lines() {
        if steps.len() >= MAX_WORKOUT_STEPS {
            break;
        }
        let line = raw_line
            .trim()
            .trim_start_matches('-')
            .trim_start_matches('*')
            .trim_start_matches('•')
            .trim();
        if line.is_empty() {
            continue;
        }
        let lower = line.to_ascii_lowercase();
        let end = if let Some(ms) = parse_duration_ms(&lower) {
            StepEnd::TimeMs { ms }
        } else if let Some(cm) = parse_distance_cm(&lower) {
            StepEnd::DistanceCm { cm }
        } else {
            continue;
        };

        let target = parse_pace_target(&lower)
            .or_else(|| parse_hr_target(&lower))
            .unwrap_or(StepTarget::Open);
        let intensity = detect_intensity(&lower);
        let name = truncate_utf8_bytes(line, MAX_STEP_NAME_BYTES).to_string();

        steps.push(WorkoutStep {
            index: steps.len() as u16,
            name,
            notes: String::new(),
            end,
            target,
            intensity,
            degraded: false,
        });
    }

    if steps.is_empty() {
        degraded = true;
        notes.push(
            "TrainAsONE calendar feed did not include explicit step lines; imported as a single workout block."
                .into(),
        );
        let end = if let Some(ms) = parse_duration_ms(&description.to_ascii_lowercase())
            .or(fallback_dur_ms)
            .filter(|&ms| ms > 0)
        {
            StepEnd::TimeMs { ms }
        } else {
            StepEnd::Open
        };
        steps.push(WorkoutStep {
            index: 0,
            name: truncate_utf8_bytes(summary, MAX_STEP_NAME_BYTES).to_string(),
            notes: String::new(),
            end,
            target: parse_pace_target(&description.to_ascii_lowercase())
                .or_else(|| parse_hr_target(&description.to_ascii_lowercase()))
                .unwrap_or(StepTarget::Open),
            intensity: StepIntensity::Active,
            degraded: true,
        });
    }

    (steps, degraded, notes)
}

/// Parse an RFC 5545 `.ics` calendar feed into `PlannedWorkout` entries within `[oldest, newest]`.
pub fn parse_ics_workouts(
    ics_text: &str,
    oldest: NaiveDate,
    newest: NaiveDate,
) -> Result<Vec<PlannedWorkout>> {
    if !ics_text.contains("BEGIN:VCALENDAR") {
        return Err(BlazeError::Provider {
            provider: "trainasone".into(),
            message: "Response is not a valid iCalendar (.ics) feed.".into(),
        });
    }

    let lines = unfold_ics_lines(ics_text);
    let mut workouts = Vec::new();
    let mut in_event = false;
    let mut uid = String::new();
    let mut summary = String::new();
    let mut description = String::new();
    let mut start_date: Option<NaiveDate> = None;
    let mut start_dt: Option<NaiveDateTime> = None;
    let mut end_dt: Option<NaiveDateTime> = None;

    for line in lines {
        if line == "BEGIN:VEVENT" {
            in_event = true;
            uid.clear();
            summary.clear();
            description.clear();
            start_date = None;
            start_dt = None;
            end_dt = None;
            continue;
        }
        if line == "END:VEVENT" {
            if in_event {
                if let Some(date) = start_date {
                    if date >= oldest && date <= newest {
                        let name = if summary.trim().is_empty() {
                            "TrainAsONE Run".to_string()
                        } else {
                            truncate_utf8_bytes(summary.trim(), MAX_NAME_BYTES).to_string()
                        };
                        let fallback_dur_ms = match (start_dt, end_dt) {
                            (Some(s), Some(e)) if e > s => {
                                let ms = (e - s).num_milliseconds();
                                if ms > 0 && ms <= 12 * 3_600_000 {
                                    Some(ms as u32)
                                } else {
                                    None
                                }
                            }
                            _ => None,
                        };
                        let (steps, degraded, degraded_notes) =
                            parse_tao_workout_steps(&name, &description, fallback_dur_ms);
                        let ext_id = if uid.trim().is_empty() {
                            format!(
                                "tao-{}-{}",
                                date.format("%Y%m%d"),
                                name.to_ascii_lowercase()
                            )
                        } else {
                            uid.trim().to_string()
                        };
                        workouts.push(PlannedWorkout {
                            provider_id: "trainasone".into(),
                            external_event_id: ext_id,
                            date: Some(date),
                            name: name.clone(),
                            description: truncate_utf8_bytes(description.trim(), MAX_DESC_BYTES)
                                .to_string(),
                            sport: "Run".into(),
                            program: WorkoutProgram {
                                name,
                                description: truncate_utf8_bytes(
                                    description.trim(),
                                    MAX_DESC_BYTES,
                                )
                                .to_string(),
                                sport: FitSport::Running,
                                sub_sport: FitSubSport::Generic,
                                steps,
                                degraded,
                            },
                            raw_fit: None,
                            degraded_notes,
                        });
                    }
                }
            }
            in_event = false;
            continue;
        }
        if !in_event {
            continue;
        }
        let Some((raw_key, raw_val)) = line.split_once(':') else {
            continue;
        };
        let key = raw_key
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_uppercase();
        match key.as_str() {
            "UID" => uid = unescape_ics_text(raw_val),
            "SUMMARY" => summary = unescape_ics_text(raw_val),
            "DESCRIPTION" => description = unescape_ics_text(raw_val),
            "DTSTART" => {
                if let Some((d, dt)) = parse_ics_date_value(raw_val) {
                    start_date = Some(d);
                    start_dt = dt;
                }
            }
            "DTEND" => {
                if let Some((_, dt)) = parse_ics_date_value(raw_val) {
                    end_dt = dt;
                }
            }
            _ => {}
        }
    }

    workouts.sort_by_key(|w| w.date);
    Ok(workouts)
}

pub struct TrainAsOneProvider {
    ics_url: String,
    client: reqwest::Client,
}

impl TrainAsOneProvider {
    pub fn new(ics_url: String) -> Self {
        let client = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self { ics_url, client }
    }

    async fn fetch_ics_text(&self) -> Result<String> {
        let url = normalize_trainasone_url(&self.ics_url)?;
        let resp = self
            .client
            .get(&url)
            .header("User-Agent", "BlazeWatchCompanion/0.2")
            .send()
            .await?;
        let status = resp.status();
        if !status.is_success() {
            return Err(BlazeError::Provider {
                provider: "trainasone".into(),
                message: format!("Calendar feed HTTP {status}"),
            });
        }
        let bytes = resp.bytes().await?;
        if bytes.len() > MAX_ICS_BYTES {
            return Err(BlazeError::Provider {
                provider: "trainasone".into(),
                message: "Calendar feed exceeds 4 MB safety limit.".into(),
            });
        }
        Ok(String::from_utf8_lossy(&bytes).into_owned())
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
        let text = self.fetch_ics_text().await?;
        let today = Local::now().date_naive();
        let workouts = parse_ics_workouts(
            &text,
            today - chrono::Duration::days(1),
            today + chrono::Duration::days(30),
        )?;
        Ok(ProviderAccount {
            id: "trainasone_ics".into(),
            name: format!("TrainAsONE ({} upcoming)", workouts.len()),
        })
    }

    async fn fetch_planned_workouts(
        &self,
        oldest: NaiveDate,
        newest: NaiveDate,
    ) -> Result<Vec<PlannedWorkout>> {
        let text = self.fetch_ics_text().await?;
        parse_ics_workouts(&text, oldest, newest)
    }

    async fn upload_activity(
        &self,
        _fit_bytes: &[u8],
        _filename: &str,
        _external_id: &str,
        _name: &str,
    ) -> Result<UploadResult> {
        Err(BlazeError::NotImplemented(
            "TrainAsONE calendar feed is pull-only (no public upload API).".into(),
        ))
    }
}
