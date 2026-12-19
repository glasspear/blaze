//! Pure Rust FIT workout decoder matching UNA SDK's `FitWorkoutReader` rules.

use crate::error::{BlazeError, Result};
use crate::fit::crc::{fit_crc, fit_crc_update};
use crate::fit::model::{
    FitSport, FitSubSport, StepEnd, StepIntensity, StepTarget, WorkoutProgram, WorkoutStep,
    MAX_REPEAT_COUNT, MAX_WORKOUT_STEPS,
};

#[derive(Clone, Debug)]
struct FieldDef {
    num: u8,
    size: u8,
    base_type: u8,
}

#[derive(Clone, Debug)]
struct MesgDef {
    global_mesg: u16,
    big_endian: bool,
    fields: Vec<FieldDef>,
    dev_bytes: usize,
}

fn read_unsigned(bytes: &[u8], base_type: u8, big_endian: bool) -> Option<u32> {
    let bt = base_type & 0x1F;
    let is_unsigned = matches!(bt, 0 | 2 | 4 | 6 | 10 | 11 | 12);
    if !is_unsigned {
        return None;
    }
    let elem_size = match bt {
        0 | 2 | 10 => 1,
        4 | 11 => 2,
        6 | 12 => 4,
        _ => return None,
    };
    if bytes.len() != elem_size {
        return None;
    }
    let mut v: u32 = 0;
    for i in 0..elem_size {
        let b = if big_endian {
            bytes[i]
        } else {
            bytes[elem_size - 1 - i]
        };
        v = (v << 8) | b as u32;
    }
    let z_type = matches!(bt, 10..=12);
    let all_ones = if elem_size == 4 {
        u32::MAX
    } else {
        (1u32 << (8 * elem_size)) - 1
    };
    if (z_type && v == 0) || (!z_type && v == all_ones) {
        None
    } else {
        Some(v)
    }
}

fn read_cstr(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

pub fn decode_workout(data: &[u8]) -> Result<WorkoutProgram> {
    if data.len() < 12 {
        return Err(BlazeError::Fit("File too short for FIT header".into()));
    }
    let header_size = data[0] as usize;
    if header_size < 12 || data.len() < header_size + 2 {
        return Err(BlazeError::Fit("Invalid FIT header size".into()));
    }
    if &data[8..12] != b".FIT" || (data[1] >> 4) > 2 {
        return Err(BlazeError::Fit("Not a supported FIT 1.x/2.x file".into()));
    }
    if header_size >= 14 {
        let want = u16::from_le_bytes([data[12], data[13]]);
        if want != 0 && want != fit_crc(&data[..12]) {
            return Err(BlazeError::Fit("Bad FIT header CRC".into()));
        }
    }
    let data_size = u32::from_le_bytes([data[4], data[5], data[6], data[7]]) as usize;
    let data_end = header_size + data_size;
    if data_end + 2 > data.len() {
        return Err(BlazeError::Fit("Truncated FIT data payload".into()));
    }

    let expected_crc = u16::from_le_bytes([data[data_end], data[data_end + 1]]);
    let actual_crc = fit_crc_update(0, &data[..data_end]);
    if expected_crc != actual_crc {
        return Err(BlazeError::Fit(format!(
            "Bad FIT file CRC: expected {expected_crc:#06x}, got {actual_crc:#06x}"
        )));
    }

    let mut pos = header_size;
    let mut defs: [Option<MesgDef>; 16] = Default::default();
    let mut file_type: Option<u8> = None;
    let mut name = String::new();
    let mut description = String::new();
    let mut sport = FitSport::Generic;
    let mut sub_sport = FitSubSport::Generic;
    let mut raw_steps: Vec<(u16, WorkoutStep)> = Vec::new();
    let mut degraded_any = false;

    while pos < data_end {
        let hdr = data[pos];
        pos += 1;
        if (hdr & 0x80) != 0 {
            // Compressed timestamp data message — not used for workouts, skip if def known
            let local_id = ((hdr >> 5) & 0x03) as usize;
            let def = defs[local_id].as_ref().ok_or_else(|| {
                BlazeError::Fit("Compressed record with undefined local id".into())
            })?;
            let skip: usize =
                def.fields.iter().map(|f| f.size as usize).sum::<usize>() + def.dev_bytes;
            if pos + skip > data_end {
                return Err(BlazeError::Fit("Truncated compressed record".into()));
            }
            pos += skip;
            continue;
        }

        let is_def = (hdr & 0x40) != 0;
        let has_dev = (hdr & 0x20) != 0;
        let local_id = (hdr & 0x0F) as usize;

        if is_def {
            if pos + 5 > data_end {
                return Err(BlazeError::Fit("Truncated definition header".into()));
            }
            let _reserved = data[pos];
            let arch = data[pos + 1];
            let big_endian = arch != 0;
            let global_mesg = if big_endian {
                u16::from_be_bytes([data[pos + 2], data[pos + 3]])
            } else {
                u16::from_le_bytes([data[pos + 2], data[pos + 3]])
            };
            let nfields = data[pos + 4] as usize;
            pos += 5;
            if pos + nfields * 3 > data_end {
                return Err(BlazeError::Fit("Truncated field definitions".into()));
            }
            let mut fields = Vec::with_capacity(nfields);
            for _ in 0..nfields {
                fields.push(FieldDef {
                    num: data[pos],
                    size: data[pos + 1],
                    base_type: data[pos + 2],
                });
                pos += 3;
            }
            let mut dev_bytes = 0usize;
            if has_dev {
                if pos >= data_end {
                    return Err(BlazeError::Fit("Truncated dev field count".into()));
                }
                let ndev = data[pos] as usize;
                pos += 1;
                if pos + ndev * 3 > data_end {
                    return Err(BlazeError::Fit("Truncated dev field definitions".into()));
                }
                for _ in 0..ndev {
                    dev_bytes += data[pos + 1] as usize;
                    pos += 3;
                }
            }
            defs[local_id] = Some(MesgDef {
                global_mesg,
                big_endian,
                fields,
                dev_bytes,
            });
        } else {
            let def = defs[local_id]
                .as_ref()
                .ok_or_else(|| BlazeError::Fit("Data record with undefined local id".into()))?
                .clone();

            let mut msg_index: Option<u16> = None;
            let mut dur_type: Option<u8> = None;
            let mut dur_val: Option<u32> = None;
            let mut tgt_type: Option<u8> = None;
            let mut tgt_val: Option<u32> = None;
            let mut custom_low: Option<u32> = None;
            let mut custom_high: Option<u32> = None;
            let mut intensity = StepIntensity::Active;
            let mut step_name = String::new();
            let mut step_notes = String::new();

            for f in &def.fields {
                let sz = f.size as usize;
                if pos + sz > data_end {
                    return Err(BlazeError::Fit("Truncated field value".into()));
                }
                let slice = &data[pos..pos + sz];
                pos += sz;

                match def.global_mesg {
                    0 => {
                        if f.num == 0 {
                            file_type =
                                read_unsigned(slice, f.base_type, def.big_endian).map(|v| v as u8);
                        }
                    }
                    26 => match f.num {
                        4 => {
                            if let Some(v) = read_unsigned(slice, f.base_type, def.big_endian) {
                                sport = FitSport::from_u8(v as u8);
                            }
                        }
                        11 => {
                            if let Some(v) = read_unsigned(slice, f.base_type, def.big_endian) {
                                sub_sport = FitSubSport::from_u8(v as u8);
                            }
                        }
                        8 => name = read_cstr(slice),
                        17 => description = read_cstr(slice),
                        _ => {}
                    },
                    27 => match f.num {
                        254 => {
                            msg_index =
                                read_unsigned(slice, f.base_type, def.big_endian).map(|v| v as u16)
                        }
                        0 => step_name = read_cstr(slice),
                        1 => {
                            dur_type =
                                read_unsigned(slice, f.base_type, def.big_endian).map(|v| v as u8)
                        }
                        2 => dur_val = read_unsigned(slice, f.base_type, def.big_endian),
                        3 => {
                            tgt_type =
                                read_unsigned(slice, f.base_type, def.big_endian).map(|v| v as u8)
                        }
                        4 => tgt_val = read_unsigned(slice, f.base_type, def.big_endian),
                        5 => custom_low = read_unsigned(slice, f.base_type, def.big_endian),
                        6 => custom_high = read_unsigned(slice, f.base_type, def.big_endian),
                        7 => {
                            if let Some(v) = read_unsigned(slice, f.base_type, def.big_endian) {
                                intensity = StepIntensity::from_fit_u8(v as u8);
                            }
                        }
                        8 => step_notes = read_cstr(slice),
                        _ => {}
                    },
                    _ => {}
                }
            }
            if pos + def.dev_bytes > data_end {
                return Err(BlazeError::Fit("Truncated dev data".into()));
            }
            pos += def.dev_bytes;

            if def.global_mesg == 27 {
                let idx = msg_index
                    .ok_or_else(|| BlazeError::Fit("Workout step missing message_index".into()))?;
                let mut degraded = false;
                let end = match dur_type.unwrap_or(5) {
                    0 => match dur_val {
                        Some(ms) => StepEnd::TimeMs { ms },
                        None => {
                            degraded = true;
                            StepEnd::Open
                        }
                    },
                    1 => match dur_val {
                        Some(cm) => StepEnd::DistanceCm { cm },
                        None => {
                            degraded = true;
                            StepEnd::Open
                        }
                    },
                    5 => StepEnd::Open,
                    6 => {
                        let from_index = dur_val.unwrap_or(0) as u16;
                        let mut count = tgt_val.unwrap_or(1);
                        if count == 0 {
                            count = 1;
                            degraded = true;
                        } else if count > MAX_REPEAT_COUNT {
                            count = MAX_REPEAT_COUNT;
                            degraded = true;
                        }
                        StepEnd::Repeat { from_index, count }
                    }
                    _ => {
                        degraded = true;
                        StepEnd::Open
                    }
                };

                let target = if matches!(end, StepEnd::Repeat { .. }) {
                    StepTarget::Open
                } else {
                    match tgt_type.unwrap_or(2) {
                        0 => match (custom_low, custom_high) {
                            (Some(lo), Some(hi)) => StepTarget::SpeedMmps { low: lo, high: hi },
                            _ => {
                                degraded = true;
                                StepTarget::Open
                            }
                        },
                        1 => {
                            let z = tgt_val.unwrap_or(0);
                            if (1..=5).contains(&z) {
                                StepTarget::HeartRateZone { zone: z as u8 }
                            } else if let (Some(lo), Some(hi)) = (custom_low, custom_high) {
                                if lo <= 100 && hi <= 100 && lo >= 1 && hi >= 1 {
                                    StepTarget::HeartRatePctMax {
                                        low: lo as u16,
                                        high: hi as u16,
                                    }
                                } else if lo > 100 && hi > 100 && lo <= 355 && hi <= 355 {
                                    StepTarget::HeartRateBpm {
                                        low: (lo - 100) as u16,
                                        high: (hi - 100) as u16,
                                    }
                                } else {
                                    degraded = true;
                                    StepTarget::Open
                                }
                            } else {
                                degraded = true;
                                StepTarget::Open
                            }
                        }
                        2 => StepTarget::Open,
                        _ => {
                            degraded = true;
                            StepTarget::Open
                        }
                    }
                };

                if degraded {
                    degraded_any = true;
                }

                raw_steps.push((
                    idx,
                    WorkoutStep {
                        index: idx,
                        name: step_name,
                        notes: step_notes,
                        end,
                        target,
                        intensity,
                        degraded,
                    },
                ));
            }
        }
    }

    if file_type != Some(5) {
        return Err(BlazeError::Fit(
            "FIT file is not a workout (file_id.type != 5)".into(),
        ));
    }
    if raw_steps.is_empty() {
        return Err(BlazeError::Fit("FIT workout has no steps".into()));
    }
    if raw_steps.len() > MAX_WORKOUT_STEPS {
        return Err(BlazeError::Fit("FIT workout exceeds max steps".into()));
    }

    raw_steps.sort_by_key(|(idx, _)| *idx);
    let steps = raw_steps.into_iter().map(|(_, s)| s).collect();

    Ok(WorkoutProgram {
        name,
        description,
        sport,
        sub_sport,
        steps,
        degraded: degraded_any,
    })
}
