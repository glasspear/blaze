//! Everfit PDF & text workout importer (#49).
//!
//! Parses coach-exported Everfit strength/conditioning PDFs (or pasted text) into
//! Blaze's `RoutineNode` structure (preserving supersets/circuits, reps, bilateral flags,
//! and rest intervals) and can convert directly into a `FitSport::Training` `WorkoutProgram`
//! for immediate sync to any UNA Watch.

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::apps::routines::{RoutineNode, RoutineStep};
use crate::error::{BlazeError, Result};
use crate::fit::model::{
    FitSport, FitSubSport, StepEnd, StepIntensity, StepTarget, WorkoutProgram, WorkoutStep,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EverfitParsedWorkout {
    pub name: String,
    #[serde(default)]
    pub equipment: Vec<String>,
    pub nodes: Vec<RoutineNode>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

/// Extract text from an Everfit PDF export and parse it into a structured workout.
pub fn parse_everfit_pdf_bytes(bytes: &[u8]) -> Result<EverfitParsedWorkout> {
    let text = pdf_extract::extract_text_from_mem(bytes)
        .map_err(|e| BlazeError::Fit(format!("Failed to read PDF text: {e}")))?;
    parse_everfit_text(&text)
}

fn slug_id(name: &str) -> String {
    let mut out = String::new();
    let mut last_underscore = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_underscore = false;
        } else if !last_underscore && !out.is_empty() {
            out.push('_');
            last_underscore = true;
        }
    }
    let trimmed = out.trim_matches('_');
    if trimmed.is_empty() {
        "exercise".to_string()
    } else {
        trimmed.chars().take(40).collect()
    }
}

fn parse_reps_or_duration(line: &str) -> (Option<u32>, Option<u32>) {
    // Pattern 1: explicit time like "45s", "30 sec", "1:00"
    if let Ok(re_sec) = Regex::new(r"(?i)\b(\d{1,3})\s*(?:s|sec|secs|seconds)\b") {
        if let Some(cap) = re_sec.captures(line) {
            if let Ok(sec) = cap[1].parse::<u32>() {
                return (None, Some(sec));
            }
        }
    }
    // Pattern 2: "12 lb x 12" / "10 kg x 8"
    if let Ok(re_wx) = Regex::new(r"(?i)\bx\s*(\d{1,3})\b") {
        if let Some(cap) = re_wx.captures(line) {
            if let Ok(reps) = cap[1].parse::<u32>() {
                return (Some(reps), None);
            }
        }
    }
    // Pattern 3: "10 reps"
    if let Ok(re_reps) = Regex::new(r"(?i)\b(\d{1,3})\s*reps?\b") {
        if let Some(cap) = re_reps.captures(line) {
            if let Ok(reps) = cap[1].parse::<u32>() {
                return (Some(reps), None);
            }
        }
    }
    // Pattern 4: bare set cell like "1. 10" or "2. 12"
    if let Ok(re_set_num) = Regex::new(r"^\d+\.\s*(\d{1,3})\s*$") {
        if let Some(cap) = re_set_num.captures(line.trim()) {
            if let Ok(reps) = cap[1].parse::<u32>() {
                return (Some(reps), None);
            }
        }
    }
    (None, None)
}

fn parse_rest_seconds(line: &str) -> Option<u32> {
    let upper = line.to_ascii_uppercase();
    if !upper.contains("REST") {
        return None;
    }
    if let Ok(re_mmss) = Regex::new(r"(?i)REST\s*[:\-]?\s*(\d{1,2}):(\d{2})") {
        if let Some(cap) = re_mmss.captures(line) {
            let m: u32 = cap[1].parse().unwrap_or(0);
            let s: u32 = cap[2].parse().unwrap_or(0);
            return Some(m * 60 + s);
        }
    }
    if let Ok(re_sec) = Regex::new(r"(?i)REST\s*[:\-]?\s*(\d{1,3})\s*(?:s|sec|secs)?") {
        if let Some(cap) = re_sec.captures(line) {
            if let Ok(sec) = cap[1].parse::<u32>() {
                if sec > 0 {
                    return Some(sec);
                }
            }
        }
    }
    Some(30)
}

fn parse_weight(line: &str) -> (Option<u32>, Option<String>) {
    if let Ok(re) = Regex::new(r"(?i)\b(\d{1,4})\s*(lb|lbs|kg|kgs)\b") {
        if let Some(cap) = re.captures(line) {
            if let Ok(val) = cap[1].parse::<u32>() {
                let unit = if cap[2].to_ascii_lowercase().starts_with("kg") {
                    "kg"
                } else {
                    "lb"
                };
                return (Some(val), Some(unit.to_string()));
            }
        }
    }
    (None, None)
}

fn clean_exercise_name(raw: &str) -> String {
    // Strip trailing inline set columns like "1. 12 lb x 12"
    if let Ok(re_tail) = Regex::new(r"\s+1\.\s+.*$") {
        return re_tail.replace(raw.trim(), "").trim().to_string();
    }
    raw.trim().to_string()
}

/// Parse raw Everfit workout text (extracted from PDF or pasted by the user).
pub fn parse_everfit_text(raw: &str) -> Result<EverfitParsedWorkout> {
    let re_block = Regex::new(
        r"(?i)^(SUPERSET|TRISET|CIRCUIT|GIANT\s+SET|WARM[\s\-]?UP|COOL[\s\-]?DOWN|BLOCK)\s*(?:[\u2013\u2014\-:]\s*)?(?:(\d+)\s*(?:sets?|rounds?|x))?",
    )
    .map_err(|e| BlazeError::Fit(e.to_string()))?;
    let re_ex = Regex::new(r"^(\d{1,2})\.\s+([A-Za-z][^\n]{2,})$")
        .map_err(|e| BlazeError::Fit(e.to_string()))?;
    let re_equip =
        Regex::new(r"(?i)^equipment\s*:\s*(.+)$").map_err(|e| BlazeError::Fit(e.to_string()))?;
    let re_page = Regex::new(r"^\d+\s*/\s*\d+$").map_err(|e| BlazeError::Fit(e.to_string()))?;

    let mut name = String::new();
    let mut equipment: Vec<String> = Vec::new();
    let mut nodes: Vec<RoutineNode> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();

    let mut cur_block_label: Option<String> = None;
    let mut cur_block_rounds: u32 = 1;
    let mut cur_block_steps: Vec<RoutineStep> = Vec::new();
    let mut cur_step: Option<RoutineStep> = None;

    let flush_step = |cur_step: &mut Option<RoutineStep>,
                      cur_block_label: &Option<String>,
                      cur_block_steps: &mut Vec<RoutineStep>,
                      nodes: &mut Vec<RoutineNode>| {
        if let Some(step) = cur_step.take() {
            if cur_block_label.is_some() {
                cur_block_steps.push(step);
            } else {
                nodes.push(RoutineNode::Step { step });
            }
        }
    };

    let flush_block = |cur_block_label: &mut Option<String>,
                       cur_block_rounds: u32,
                       cur_block_steps: &mut Vec<RoutineStep>,
                       nodes: &mut Vec<RoutineNode>| {
        if let Some(label) = cur_block_label.take() {
            if !cur_block_steps.is_empty() {
                let steps = std::mem::take(cur_block_steps);
                if cur_block_rounds > 1 {
                    nodes.push(RoutineNode::RepeatBlock {
                        label: Some(label),
                        rounds: cur_block_rounds.clamp(1, 20),
                        rest_between_rounds_s: Some(60),
                        steps,
                    });
                } else {
                    for s in steps {
                        nodes.push(RoutineNode::Step { step: s });
                    }
                }
            }
        }
    };

    for raw_line in raw.lines() {
        let line = raw_line.trim();
        if line.is_empty() || re_page.is_match(line) {
            continue;
        }

        if let Some(cap) = re_equip.captures(line) {
            equipment = cap[1]
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            continue;
        }

        if let Some(cap) = re_block.captures(line) {
            flush_step(
                &mut cur_step,
                &cur_block_label,
                &mut cur_block_steps,
                &mut nodes,
            );
            flush_block(
                &mut cur_block_label,
                cur_block_rounds,
                &mut cur_block_steps,
                &mut nodes,
            );
            cur_block_label = Some(cap[1].trim().to_string());
            cur_block_rounds = cap
                .get(2)
                .and_then(|m| m.as_str().parse::<u32>().ok())
                .unwrap_or(1)
                .clamp(1, 20);
            continue;
        }

        if let Some(cap) = re_ex.captures(line) {
            flush_step(
                &mut cur_step,
                &cur_block_label,
                &mut cur_block_steps,
                &mut nodes,
            );
            let ex_rest = cap[2].trim();
            let ex_name = clean_exercise_name(ex_rest);
            let (reps, dur) = parse_reps_or_duration(ex_rest);
            let (weight, weight_unit) = parse_weight(ex_rest);
            let rest_s = parse_rest_seconds(ex_rest);
            let bilateral = ex_rest.to_ascii_lowercase().contains("each side")
                || ex_rest.to_ascii_lowercase().contains("per side");
            cur_step = Some(RoutineStep {
                id: slug_id(&ex_name),
                name: ex_name,
                duration_s: dur,
                sets: if cur_block_label.is_some() {
                    Some(1)
                } else {
                    Some(cur_block_rounds.max(1))
                },
                reps: reps.or(if dur.is_none() { Some(10) } else { None }),
                rest_s,
                weight,
                weight_unit,
                hr_zone: None,
                bilateral,
            });
            continue;
        }

        // Metadata lines belonging to the current exercise
        if let Some(ref mut step) = cur_step {
            let lower = line.to_ascii_lowercase();
            if lower.contains("each side") || lower.contains("per side") {
                step.bilateral = true;
            }
            if let Some(rest) = parse_rest_seconds(line) {
                step.rest_s = Some(rest);
                continue;
            }
            let (reps, dur) = parse_reps_or_duration(line);
            if let Some(d) = dur {
                step.duration_s = Some(d);
            } else if let Some(r) = reps {
                step.reps = Some(r);
            }
            if step.weight.is_none() {
                let (w, wu) = parse_weight(line);
                if let Some(val) = w {
                    step.weight = Some(val);
                    step.weight_unit = wu;
                }
            }
            continue;
        }

        // First unclaimed heading becomes the workout name
        if name.is_empty() {
            // Strip trailing multi-space athlete name if present on the same line
            let cleaned = line.split("   ").next().unwrap_or(line).trim();
            if cleaned.len() >= 3 {
                name = cleaned.to_string();
            }
        }
    }

    flush_step(
        &mut cur_step,
        &cur_block_label,
        &mut cur_block_steps,
        &mut nodes,
    );
    flush_block(
        &mut cur_block_label,
        cur_block_rounds,
        &mut cur_block_steps,
        &mut nodes,
    );

    if nodes.is_empty() {
        return Err(BlazeError::Fit(
            "No exercises found. Make sure lines start with numbered exercises (e.g. '1. Goblet Squat').".into(),
        ));
    }

    if name.is_empty() {
        name = "Everfit Strength".to_string();
        warnings.push("Workout title not detected; defaulted to 'Everfit Strength'.".into());
    }

    Ok(EverfitParsedWorkout {
        name,
        equipment,
        nodes,
        warnings,
    })
}

/// Convert a parsed Everfit workout into a valid `FitSport::Training` `WorkoutProgram`
/// so it can be synced straight to any UNA Watch today.
pub fn everfit_to_fit_training_program(parsed: &EverfitParsedWorkout) -> WorkoutProgram {
    let mut steps: Vec<WorkoutStep> = Vec::new();

    let push_exercise = |steps: &mut Vec<WorkoutStep>, s: &RoutineStep| {
        let note = match (s.reps, s.duration_s, s.bilateral) {
            (Some(r), None, true) => format!("{r} reps each side"),
            (Some(r), None, false) => format!("{r} reps"),
            (None, Some(d), true) => format!("{d}s each side"),
            (None, Some(d), false) => format!("{d}s hold"),
            _ => String::new(),
        };
        let end = match s.duration_s {
            Some(d) if d > 0 => StepEnd::TimeMs { ms: d * 1000 },
            _ => StepEnd::Open,
        };
        steps.push(WorkoutStep {
            index: steps.len() as u16,
            name: s.name.clone(),
            notes: note,
            end,
            target: StepTarget::Open,
            intensity: StepIntensity::Active,
            degraded: false,
        });
        if let Some(rest_s) = s.rest_s.filter(|&r| r > 0) {
            steps.push(WorkoutStep {
                index: steps.len() as u16,
                name: "Rest".to_string(),
                notes: String::new(),
                end: StepEnd::TimeMs { ms: rest_s * 1000 },
                target: StepTarget::Open,
                intensity: StepIntensity::Rest,
                degraded: false,
            });
        }
    };

    for node in &parsed.nodes {
        match node {
            RoutineNode::Step { step } => push_exercise(&mut steps, step),
            RoutineNode::RepeatBlock {
                rounds,
                steps: block_steps,
                ..
            } => {
                if block_steps.is_empty() {
                    continue;
                }
                let from_index = steps.len() as u16;
                for s in block_steps {
                    push_exercise(&mut steps, s);
                }
                steps.push(WorkoutStep {
                    index: steps.len() as u16,
                    name: format!("Repeat {rounds}x"),
                    notes: String::new(),
                    end: StepEnd::Repeat {
                        from_index,
                        count: (*rounds).clamp(1, 99),
                    },
                    target: StepTarget::Open,
                    intensity: StepIntensity::Active,
                    degraded: false,
                });
            }
        }
    }

    WorkoutProgram {
        name: parsed.name.clone(),
        description: if parsed.equipment.is_empty() {
            "Imported from Everfit".to_string()
        } else {
            format!("Equipment: {}", parsed.equipment.join(", "))
        },
        sport: FitSport::Training,
        sub_sport: FitSubSport::Generic,
        steps,
        degraded: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fit::workout_writer::{encode_workout, validate_program};

    #[test]
    fn parses_everfit_run_strength_540_superset() {
        let sample = "\
RUN|STRENGTH (540)   Rory Craig-Barnes
Dec 23, 2026
Equipment: Barbell, Dip Station, Dumbbell, Resistance Band
SUPERSET — 3 Sets
1. Dumbbell Seated Military Press 1. 12 lb x 12
REST
2. 12 lb x 12
REST
3. 12 lb x 12
REST
Each side 12 lbs in each hand
2. Dumbbell Lateral Raise 1. 10 lb x 10
REST
Each side
3. Band Pull Apart (Stars) 1. 10
REST
4. Tricep Dips 1. 10
REST
Each side
5. Push Up to Side Plank 1. 10
REST
1 / 1";

        let parsed = parse_everfit_text(sample).expect("parse everfit superset");
        assert_eq!(parsed.name, "RUN|STRENGTH (540)");
        assert_eq!(
            parsed.equipment,
            vec!["Barbell", "Dip Station", "Dumbbell", "Resistance Band"]
        );
        assert_eq!(parsed.nodes.len(), 1);

        match &parsed.nodes[0] {
            RoutineNode::RepeatBlock { rounds, steps, .. } => {
                assert_eq!(*rounds, 3);
                assert_eq!(steps.len(), 5);
                assert_eq!(steps[0].name, "Dumbbell Seated Military Press");
                assert_eq!(steps[0].reps, Some(12));
                assert_eq!(steps[0].weight, Some(12));
                assert_eq!(steps[0].weight_unit.as_deref(), Some("lb"));
                assert!(steps[0].bilateral);
                assert_eq!(steps[0].rest_s, Some(30));
                assert_eq!(steps[1].reps, Some(10));
                assert!(steps[1].bilateral);
                assert_eq!(steps[2].name, "Band Pull Apart (Stars)");
                assert_eq!(steps[2].reps, Some(10));
                assert!(!steps[2].bilateral);
            }
            _ => panic!("Expected RepeatBlock"),
        }

        let fit_prog = everfit_to_fit_training_program(&parsed);
        assert_eq!(fit_prog.sport, FitSport::Training);
        validate_program(&fit_prog).expect("validate fit program");
        let bytes = encode_workout(&fit_prog).expect("encode workout");
        assert!(bytes.len() > 64);
    }

    #[test]
    fn parses_timed_holds_and_explicit_rest() {
        let sample = "\
Core Finisher
CIRCUIT - 2 Rounds
1. Side Plank 45 sec
Each side
REST 20s
2. Dead Bug 12 reps
REST 1:00";

        let parsed = parse_everfit_text(sample).expect("parse everfit superset");
        assert_eq!(parsed.name, "Core Finisher");
        match &parsed.nodes[0] {
            RoutineNode::RepeatBlock { rounds, steps, .. } => {
                assert_eq!(*rounds, 2);
                assert_eq!(steps.len(), 2);
                assert_eq!(steps[0].duration_s, Some(45));
                assert!(steps[0].bilateral);
                assert_eq!(steps[0].rest_s, Some(20));
                assert_eq!(steps[1].reps, Some(12));
                assert_eq!(steps[1].rest_s, Some(60));
            }
            _ => panic!("Expected RepeatBlock"),
        }
    }
}
