//! Activity calorie estimation (FIT recorded > Keytel HR > distance/MET fallback)
//! and daily BMR / TDEE calculation (Mifflin-St Jeor).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CalorieEstimate {
    pub kcal: u32,
    pub estimated: bool,
    pub method: String,
}

pub fn baseline_multiplier(activity_level: &str) -> f64 {
    match activity_level.trim().to_ascii_lowercase().as_str() {
        "sedentary" => 1.2,
        "active" => 1.4,
        "very_active" => 1.5,
        _ => 1.3, // lightly_active default
    }
}

pub fn compute_bmr_kcal(
    weight_kg: f64,
    height_cm: Option<f64>,
    birth_year: Option<u16>,
    sex: &str,
    current_year: i32,
) -> f64 {
    let h = height_cm
        .filter(|v| (100.0..=250.0).contains(v))
        .unwrap_or(172.0);
    let age = birth_year
        .map(|y| (current_year - i32::from(y)).clamp(12, 100) as f64)
        .unwrap_or(35.0);
    let base = 10.0 * weight_kg + 6.25 * h - 5.0 * age;
    match sex.trim().to_ascii_lowercase().as_str() {
        "male" => base + 5.0,
        "female" => base - 161.0,
        _ => base - 78.0, // midpoint between male (+5) and female (-161)
    }
}

#[allow(clippy::too_many_arguments)]
pub fn estimate_activity_calories(
    recorded: Option<u32>,
    sport: &str,
    duration_ms: u64,
    distance_m: f64,
    avg_hr: Option<u8>,
    weight_kg: Option<f64>,
    birth_year: Option<u16>,
    sex: &str,
    current_year: i32,
) -> Option<CalorieEstimate> {
    if let Some(kcal) = recorded.filter(|&k| k > 0) {
        return Some(CalorieEstimate {
            kcal,
            estimated: false,
            method: "recorded".into(),
        });
    }

    let kg = weight_kg.filter(|w| (20.0..=300.0).contains(w))?;
    let minutes = duration_ms as f64 / 60_000.0;
    if minutes <= 0.0 {
        return None;
    }

    // 1. Keytel (2005) HR-based formula when average HR and >= 1 min duration are available.
    if let Some(hr) = avg_hr.filter(|&h| h >= 70) {
        if duration_ms >= 60_000 {
            let age = birth_year
                .map(|y| (current_year - i32::from(y)).clamp(12, 100) as f64)
                .unwrap_or(35.0);
            let hr_f = f64::from(hr);
            let male_kj_per_min = -55.0969 + (0.6309 * hr_f) + (0.1988 * kg) + (0.2017 * age);
            let female_kj_per_min = -20.4022 + (0.4472 * hr_f) - (0.1263 * kg) + (0.074 * age);
            let kj_per_min = match sex.trim().to_ascii_lowercase().as_str() {
                "male" => male_kj_per_min,
                "female" => female_kj_per_min,
                _ => (male_kj_per_min + female_kj_per_min) * 0.5,
            };
            let kcal = (kj_per_min / 4.184) * minutes;
            if kcal.is_finite() && kcal >= 5.0 {
                return Some(CalorieEstimate {
                    kcal: kcal.round() as u32,
                    estimated: true,
                    method: "hr_keytel".into(),
                });
            }
        }
    }

    // 2. Distance / MET fallback when HR is absent.
    let s = sport.trim().to_ascii_lowercase();
    let is_run = s.contains("run") || s == "treadmill" || s == "track" || s == "street";
    let is_cycle = s.contains("cycl") || s.contains("bik") || s.contains("ride");
    if is_run && distance_m >= 200.0 {
        let km = distance_m / 1000.0;
        let kcal = 1.036 * kg * km;
        return Some(CalorieEstimate {
            kcal: kcal.round() as u32,
            estimated: true,
            method: "distance".into(),
        });
    }
    if is_cycle && distance_m >= 500.0 {
        let km = distance_m / 1000.0;
        let kcal = 0.45 * kg * km;
        return Some(CalorieEstimate {
            kcal: kcal.round() as u32,
            estimated: true,
            method: "distance".into(),
        });
    }

    let met = if s.contains("strength") || s.contains("weight") {
        5.0
    } else if s.contains("stretch") || s.contains("yoga") || s.contains("flexib") {
        2.5
    } else if s.contains("hik") {
        6.0
    } else if s.contains("walk") {
        3.5
    } else if is_cycle {
        7.5
    } else if is_run {
        9.8
    } else {
        4.5
    };
    let hours = minutes / 60.0;
    let kcal = met * kg * hours;
    if kcal.is_finite() && kcal >= 1.0 {
        Some(CalorieEstimate {
            kcal: kcal.round() as u32,
            estimated: true,
            method: "met".into(),
        })
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefers_recorded_calories() {
        let res = estimate_activity_calories(
            Some(512),
            "running",
            1_800_000,
            5_000.0,
            Some(155),
            Some(70.0),
            Some(1990),
            "male",
            2026,
        )
        .unwrap();
        assert_eq!(res.kcal, 512);
        assert!(!res.estimated);
        assert_eq!(res.method, "recorded");
    }

    #[test]
    fn estimates_with_keytel_hr_when_available() {
        let res = estimate_activity_calories(
            None,
            "running",
            1_800_000, // 30 min
            5_000.0,
            Some(155),
            Some(70.0),
            Some(1990),
            "male",
            2026,
        )
        .unwrap();
        assert!(res.estimated);
        assert_eq!(res.method, "hr_keytel");
        assert!(
            res.kcal > 250 && res.kcal < 600,
            "unexpected kcal: {}",
            res.kcal
        );
    }

    #[test]
    fn falls_back_to_distance_and_met() {
        let run = estimate_activity_calories(
            None,
            "running",
            3_000_000,
            10_000.0,
            None,
            Some(70.0),
            None,
            "unspecified",
            2026,
        )
        .unwrap();
        assert_eq!(run.method, "distance");
        assert_eq!(run.kcal, 725); // round(1.036 * 70 * 10)

        let strength = estimate_activity_calories(
            None,
            "strength",
            3_600_000,
            0.0,
            None,
            Some(70.0),
            None,
            "unspecified",
            2026,
        )
        .unwrap();
        assert_eq!(strength.method, "met");
        assert_eq!(strength.kcal, 350); // 5.0 * 70 * 1.0
    }

    #[test]
    fn computes_mifflin_st_jeor_bmr_and_multiplier() {
        let male = compute_bmr_kcal(70.0, Some(175.0), Some(1990), "male", 2026);
        assert!((male - 1618.75).abs() < 0.01);
        let female = compute_bmr_kcal(60.0, Some(165.0), Some(1990), "female", 2026);
        assert!((female - 1290.25).abs() < 0.01);
        assert!((baseline_multiplier("sedentary") - 1.2).abs() < 1e-6);
        assert!((baseline_multiplier("very_active") - 1.5).abs() < 1e-6);
    }
}
