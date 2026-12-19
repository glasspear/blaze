//! Pure Rust binary FIT workout encoder matching UNA SDK's `FitWorkoutReader`.

use chrono::Utc;

use crate::error::{BlazeError, Result};
use crate::fit::crc::fit_crc;
use crate::fit::model::{
    truncate_utf8_bytes, StepEnd, StepTarget, WorkoutProgram, WorkoutStep, MAX_DESC_BYTES,
    MAX_NAME_BYTES, MAX_REPEAT_COUNT, MAX_REPEAT_DEPTH, MAX_STEP_NAME_BYTES, MAX_STEP_NOTES_BYTES,
    MAX_WORKOUT_STEPS,
};

const FIT_EPOCH_UNIX: i64 = 631_065_600; // 1989-12-31T00:00:00Z
const PROTOCOL_VERSION_2_0: u8 = 0x20;
const PROFILE_VERSION: u16 = 2132;

const MESG_FILE_ID: u16 = 0;
const MESG_WORKOUT: u16 = 26;
const MESG_WORKOUT_STEP: u16 = 27;

const BASE_ENUM: u8 = 0x00;
const BASE_STRING: u8 = 0x07;
const BASE_UINT16: u8 = 0x84;
const BASE_UINT32: u8 = 0x86;

const FILE_TYPE_WORKOUT: u8 = 5;
const MANUFACTURER_UNA: u16 = 351;
const PRODUCT_UNA_WATCH: u16 = 1;

const INVALID_UINT32: u32 = 0xFFFF_FFFF;

pub fn validate_program(program: &WorkoutProgram) -> Result<()> {
    if program.steps.is_empty() {
        return Err(BlazeError::Fit("Workout has no steps".into()));
    }
    if program.steps.len() > MAX_WORKOUT_STEPS {
        return Err(BlazeError::Fit(format!(
            "Workout has {} steps (max {MAX_WORKOUT_STEPS})",
            program.steps.len()
        )));
    }

    let mut repeat_ranges: Vec<(u16, u16)> = Vec::new();
    for (idx, step) in program.steps.iter().enumerate() {
        if let StepEnd::Repeat { from_index, count } = step.end {
            if from_index as usize >= idx {
                return Err(BlazeError::Fit(format!(
                    "Repeat step {idx} points to non-earlier step {from_index}"
                )));
            }
            if count == 0 || count > MAX_REPEAT_COUNT {
                return Err(BlazeError::Fit(format!(
                    "Repeat step {idx} count {count} out of range 1..={MAX_REPEAT_COUNT}"
                )));
            }
            let end_idx = idx as u16;
            for &(prev_from, prev_end) in &repeat_ranges {
                let disjoint = end_idx < prev_from || from_index > prev_end;
                let nested_inside = from_index >= prev_from && end_idx <= prev_end;
                let encloses = from_index <= prev_from && end_idx >= prev_end;
                if !(disjoint || nested_inside || encloses) {
                    return Err(BlazeError::Fit(format!(
                        "Repeat block {from_index}..={end_idx} overlaps {prev_from}..={prev_end}"
                    )));
                }
            }
            repeat_ranges.push((from_index, end_idx));
        }
    }

    // Check max nesting depth.
    for &(from_a, end_a) in &repeat_ranges {
        let depth = repeat_ranges
            .iter()
            .filter(|&&(from_b, end_b)| from_b <= from_a && end_b >= end_a)
            .count();
        if depth > MAX_REPEAT_DEPTH {
            return Err(BlazeError::Fit(format!(
                "Repeat nesting depth {depth} exceeds max {MAX_REPEAT_DEPTH}"
            )));
        }
    }

    Ok(())
}

fn write_def(buf: &mut Vec<u8>, local_id: u8, global_mesg: u16, fields: &[(u8, u8, u8)]) {
    buf.push(0x40 | (local_id & 0x0F)); // definition message, little-endian
    buf.push(0x00); // reserved
    buf.push(0x00); // architecture: little-endian
    buf.extend_from_slice(&global_mesg.to_le_bytes());
    buf.push(fields.len() as u8);
    for &(num, size, base_type) in fields {
        buf.push(num);
        buf.push(size);
        buf.push(base_type);
    }
}

fn write_fixed_string(buf: &mut Vec<u8>, s: &str, max_content_bytes: usize, total_size: usize) {
    let trimmed = truncate_utf8_bytes(s, max_content_bytes);
    let bytes = trimmed.as_bytes();
    buf.extend_from_slice(bytes);
    for _ in bytes.len()..total_size {
        buf.push(0);
    }
}

fn fit_now_timestamp() -> u32 {
    let secs = Utc::now().timestamp() - FIT_EPOCH_UNIX;
    if secs < 0 {
        0
    } else {
        secs as u32
    }
}

/// Encode a `WorkoutProgram` as a complete binary FIT workout file using the current UTC time.
pub fn encode_workout(program: &WorkoutProgram) -> Result<Vec<u8>> {
    encode_workout_with_timestamp(program, fit_now_timestamp())
}

/// Encode a `WorkoutProgram` as a complete binary FIT workout file with an explicit FIT timestamp
/// for `FileId::time_created` (seconds since 1989-12-31T00:00:00Z).
pub fn encode_workout_with_timestamp(
    program: &WorkoutProgram,
    time_created_fit: u32,
) -> Result<Vec<u8>> {
    validate_program(program)?;

    let mut data = Vec::with_capacity(512 + program.steps.len() * 128);

    // 1. FileId message (local 0)
    write_def(
        &mut data,
        0,
        MESG_FILE_ID,
        &[
            (0, 1, BASE_ENUM),   // type = workout (5)
            (1, 2, BASE_UINT16), // manufacturer
            (2, 2, BASE_UINT16), // product
            (4, 4, BASE_UINT32), // time_created
        ],
    );
    data.push(0x00);
    data.push(FILE_TYPE_WORKOUT);
    data.extend_from_slice(&MANUFACTURER_UNA.to_le_bytes());
    data.extend_from_slice(&PRODUCT_UNA_WATCH.to_le_bytes());
    data.extend_from_slice(&time_created_fit.to_le_bytes());

    // 2. Workout message (local 1)
    let name_bytes = truncate_utf8_bytes(&program.name, MAX_NAME_BYTES).len();
    let name_size = (name_bytes + 1).clamp(2, 64) as u8;
    let desc_bytes = truncate_utf8_bytes(&program.description, MAX_DESC_BYTES).len();
    let include_desc = desc_bytes > 0;
    let desc_size = if include_desc {
        (desc_bytes + 1).min(255) as u8
    } else {
        0
    };

    let mut wkt_fields = vec![
        (4, 1, BASE_ENUM),   // sport
        (6, 2, BASE_UINT16), // num_valid_steps
        (8, name_size, BASE_STRING),
        (11, 1, BASE_ENUM), // sub_sport
    ];
    if include_desc {
        wkt_fields.push((17, desc_size, BASE_STRING));
    }
    write_def(&mut data, 1, MESG_WORKOUT, &wkt_fields);
    data.push(0x01);
    data.push(program.sport as u8);
    data.extend_from_slice(&(program.steps.len() as u16).to_le_bytes());
    write_fixed_string(
        &mut data,
        &program.name,
        (name_size - 1) as usize,
        name_size as usize,
    );
    data.push(program.sub_sport as u8);
    if include_desc {
        write_fixed_string(
            &mut data,
            &program.description,
            (desc_size - 1) as usize,
            desc_size as usize,
        );
    }

    // 3. WorkoutStep messages (local 2)
    let step_name_size = (MAX_STEP_NAME_BYTES + 1) as u8; // 32
    let step_notes_size = (MAX_STEP_NOTES_BYTES + 1) as u8; // 64
    write_def(
        &mut data,
        2,
        MESG_WORKOUT_STEP,
        &[
            (254, 2, BASE_UINT16),             // message_index
            (0, step_name_size, BASE_STRING),  // wkt_step_name
            (1, 1, BASE_ENUM),                 // duration_type
            (2, 4, BASE_UINT32),               // duration_value
            (3, 1, BASE_ENUM),                 // target_type
            (4, 4, BASE_UINT32),               // target_value
            (5, 4, BASE_UINT32),               // custom_target_value_low
            (6, 4, BASE_UINT32),               // custom_target_value_high
            (7, 1, BASE_ENUM),                 // intensity
            (8, step_notes_size, BASE_STRING), // notes
        ],
    );

    for (idx, step) in program.steps.iter().enumerate() {
        write_step_data(&mut data, idx as u16, step, step_name_size, step_notes_size);
    }

    // Assemble 14-byte header + data + 2-byte file CRC
    let mut file = Vec::with_capacity(14 + data.len() + 2);
    file.push(14u8);
    file.push(PROTOCOL_VERSION_2_0);
    file.extend_from_slice(&PROFILE_VERSION.to_le_bytes());
    file.extend_from_slice(&(data.len() as u32).to_le_bytes());
    file.extend_from_slice(b".FIT");
    let hdr_crc = fit_crc(&file);
    file.extend_from_slice(&hdr_crc.to_le_bytes());
    file.extend_from_slice(&data);
    let file_crc = fit_crc(&file);
    file.extend_from_slice(&file_crc.to_le_bytes());

    Ok(file)
}

fn write_step_data(
    data: &mut Vec<u8>,
    msg_index: u16,
    step: &WorkoutStep,
    name_size: u8,
    notes_size: u8,
) {
    let (dur_type, dur_val, tgt_type, tgt_val, low, high) = match step.end {
        StepEnd::Repeat { from_index, count } => (
            6u8,
            from_index as u32,
            2u8,
            count,
            INVALID_UINT32,
            INVALID_UINT32,
        ),
        end => {
            let (dt, dv) = match end {
                StepEnd::TimeMs { ms } => (0u8, ms),
                StepEnd::DistanceCm { cm } => (1u8, cm),
                StepEnd::Open => (5u8, INVALID_UINT32),
                StepEnd::Repeat { .. } => unreachable!(),
            };
            let (tt, tv, cl, ch) = match step.target {
                StepTarget::Open => (2u8, 0u32, INVALID_UINT32, INVALID_UINT32),
                StepTarget::SpeedMmps { low, high } => (0u8, 0u32, low, high),
                StepTarget::HeartRateZone { zone } => {
                    let z = zone.clamp(1, 5) as u32;
                    (1u8, z, INVALID_UINT32, INVALID_UINT32)
                }
                StepTarget::HeartRatePctMax { low, high } => {
                    let lo = (low.clamp(1, 100)) as u32;
                    let hi = (high.clamp(1, 100)) as u32;
                    (1u8, 0u32, lo, hi)
                }
                StepTarget::HeartRateBpm { low, high } => {
                    // FIT convention: > 100 means bpm + 100.
                    let lo = (low.clamp(1, 255) as u32) + 100;
                    let hi = (high.clamp(1, 255) as u32) + 100;
                    (1u8, 0u32, lo, hi)
                }
            };
            (dt, dv, tt, tv, cl, ch)
        }
    };

    data.push(0x02);
    data.extend_from_slice(&msg_index.to_le_bytes());
    write_fixed_string(data, &step.name, MAX_STEP_NAME_BYTES, name_size as usize);
    data.push(dur_type);
    data.extend_from_slice(&dur_val.to_le_bytes());
    data.push(tgt_type);
    data.extend_from_slice(&tgt_val.to_le_bytes());
    data.extend_from_slice(&low.to_le_bytes());
    data.extend_from_slice(&high.to_le_bytes());
    data.push(step.intensity as u8);
    write_fixed_string(data, &step.notes, MAX_STEP_NOTES_BYTES, notes_size as usize);
}
