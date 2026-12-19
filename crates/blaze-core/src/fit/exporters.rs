//! GPX 1.1 and TCX v2 exporters plus TCX importer.

use std::fmt::Write;

use chrono::{DateTime, Utc};
use quick_xml::events::Event;
use quick_xml::Reader;

use crate::error::{BlazeError, Result};
use crate::fit::activity_reader::{compute_splits, haversine_m};
use crate::fit::model::{ParsedActivity, TrackPoint};

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub fn export_gpx(activity: &ParsedActivity) -> String {
    let mut xml = String::with_capacity(activity.trackpoints.len() * 140 + 512);
    xml.push_str(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<gpx version="1.1" creator="Blaze"
  xmlns="http://www.topografix.com/GPX/1/1"
  xmlns:gpxtpx="http://www.garmin.com/xmlschemas/TrackPointExtension/v1">
  <trk>
"#,
    );
    let _ = writeln!(xml, "    <name>{}</name>", xml_escape(&activity.name));
    let _ = writeln!(xml, "    <type>{}</type>", xml_escape(&activity.sport));
    xml.push_str("    <trkseg>\n");

    for tp in &activity.trackpoints {
        let (Some(lat), Some(lon)) = (tp.lat, tp.lon) else {
            continue;
        };
        let _ = writeln!(xml, r#"      <trkpt lat="{lat:.7}" lon="{lon:.7}">"#);
        if let Some(alt) = tp.altitude_m {
            let _ = writeln!(xml, "        <ele>{alt:.1}</ele>");
        }
        if let Some(ts) = tp.timestamp {
            let _ = writeln!(xml, "        <time>{}</time>", ts.to_rfc3339());
        }
        if tp.hr.is_some() || tp.cadence.is_some() {
            xml.push_str("        <extensions>\n          <gpxtpx:TrackPointExtension>\n");
            if let Some(hr) = tp.hr {
                let _ = writeln!(xml, "            <gpxtpx:hr>{hr}</gpxtpx:hr>");
            }
            if let Some(cad) = tp.cadence {
                let _ = writeln!(xml, "            <gpxtpx:cad>{cad}</gpxtpx:cad>");
            }
            xml.push_str("          </gpxtpx:TrackPointExtension>\n        </extensions>\n");
        }
        xml.push_str("      </trkpt>\n");
    }

    xml.push_str("    </trkseg>\n  </trk>\n</gpx>\n");
    xml
}

pub fn export_tcx(activity: &ParsedActivity) -> String {
    let mut xml = String::with_capacity(activity.trackpoints.len() * 180 + 512);
    let sport_attr = match activity.sport.to_lowercase().as_str() {
        "cycling" | "biking" => "Biking",
        "running" | "trail" | "treadmill" | "track" => "Running",
        _ => "Other",
    };
    let start_iso = activity.started_at.unwrap_or_else(Utc::now).to_rfc3339();

    xml.push_str(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<TrainingCenterDatabase xmlns="http://www.garmin.com/xmlschemas/TrainingCenterDatabase/v2">
  <Activities>
"#,
    );
    let _ = writeln!(xml, r#"    <Activity Sport="{sport_attr}">"#);
    let _ = writeln!(xml, "      <Id>{start_iso}</Id>");
    let _ = writeln!(xml, r#"      <Lap StartTime="{start_iso}">"#);
    let _ = writeln!(
        xml,
        "        <TotalTimeSeconds>{:.1}</TotalTimeSeconds>",
        activity.duration_ms as f64 / 1000.0
    );
    let _ = writeln!(
        xml,
        "        <DistanceMeters>{:.1}</DistanceMeters>",
        activity.distance_m
    );
    let _ = writeln!(
        xml,
        "        <Calories>{}</Calories>",
        activity.calories.unwrap_or(0)
    );
    if let Some(hr) = activity.avg_hr {
        let _ = writeln!(
            xml,
            "        <AverageHeartRateBpm><Value>{hr}</Value></AverageHeartRateBpm>"
        );
    }
    if let Some(hr) = activity.max_hr {
        let _ = writeln!(
            xml,
            "        <MaximumHeartRateBpm><Value>{hr}</Value></MaximumHeartRateBpm>"
        );
    }
    xml.push_str("        <Intensity>Active</Intensity>\n        <TriggerMethod>Manual</TriggerMethod>\n        <Track>\n");

    for tp in &activity.trackpoints {
        xml.push_str("          <Trackpoint>\n");
        if let Some(ts) = tp.timestamp {
            let _ = writeln!(xml, "            <Time>{}</Time>", ts.to_rfc3339());
        }
        if let (Some(lat), Some(lon)) = (tp.lat, tp.lon) {
            let _ = writeln!(
                xml,
                "            <Position><LatitudeDegrees>{lat:.7}</LatitudeDegrees><LongitudeDegrees>{lon:.7}</LongitudeDegrees></Position>"
            );
        }
        if let Some(alt) = tp.altitude_m {
            let _ = writeln!(xml, "            <AltitudeMeters>{alt:.1}</AltitudeMeters>");
        }
        if let Some(dist) = tp.distance_m {
            let _ = writeln!(
                xml,
                "            <DistanceMeters>{dist:.1}</DistanceMeters>"
            );
        }
        if let Some(hr) = tp.hr {
            let _ = writeln!(
                xml,
                "            <HeartRateBpm><Value>{hr}</Value></HeartRateBpm>"
            );
        }
        xml.push_str("          </Trackpoint>\n");
    }

    xml.push_str("        </Track>\n      </Lap>\n    </Activity>\n  </Activities>\n</TrainingCenterDatabase>\n");
    xml
}

pub fn import_tcx(xml: &str, fallback_name: &str) -> Result<ParsedActivity> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut sport = "running".to_string();
    let mut started_at: Option<DateTime<Utc>> = None;
    let mut trackpoints: Vec<TrackPoint> = Vec::new();
    let mut current_tp: Option<TrackPoint> = None;
    let mut in_hr = false;
    let mut current_tag = String::new();
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_string();
                let local = name.rsplit(':').next().unwrap_or(&name).to_string();
                if local == "Activity" {
                    for attr in e.attributes().flatten() {
                        if attr.key.as_ref() == b"Sport" {
                            sport = String::from_utf8_lossy(&attr.value).to_lowercase();
                        }
                    }
                } else if local == "Trackpoint" {
                    current_tp = Some(TrackPoint {
                        timestamp: None,
                        elapsed_s: trackpoints.len() as f64,
                        lat: None,
                        lon: None,
                        distance_m: None,
                        speed_mps: None,
                        altitude_m: None,
                        hr: None,
                        cadence: None,
                    });
                } else if local == "HeartRateBpm" {
                    in_hr = true;
                }
                current_tag = local;
            }
            Ok(Event::End(e)) => {
                let name = String::from_utf8_lossy(e.name().as_ref()).to_string();
                let local = name.rsplit(':').next().unwrap_or(&name);
                if local == "Trackpoint" {
                    if let Some(mut tp) = current_tp.take() {
                        if started_at.is_none() {
                            started_at = tp.timestamp;
                        }
                        if let (Some(t), Some(s)) = (tp.timestamp, started_at) {
                            tp.elapsed_s = (t - s).num_milliseconds().max(0) as f64 / 1000.0;
                        }
                        trackpoints.push(tp);
                    }
                } else if local == "HeartRateBpm" {
                    in_hr = false;
                }
                current_tag.clear();
            }
            Ok(Event::Text(t)) => {
                let text = t
                    .unescape()
                    .map_err(|e| BlazeError::Xml(e.to_string()))?
                    .into_owned();
                if let Some(ref mut tp) = current_tp {
                    match current_tag.as_str() {
                        "Time" => {
                            tp.timestamp = DateTime::parse_from_rfc3339(&text)
                                .ok()
                                .map(|d| d.with_timezone(&Utc));
                        }
                        "LatitudeDegrees" => tp.lat = text.parse().ok(),
                        "LongitudeDegrees" => tp.lon = text.parse().ok(),
                        "AltitudeMeters" => tp.altitude_m = text.parse().ok(),
                        "DistanceMeters" => tp.distance_m = text.parse().ok(),
                        "Value" if in_hr => tp.hr = text.parse::<u8>().ok(),
                        "Cadence" => tp.cadence = text.parse::<u8>().ok(),
                        _ => {}
                    }
                } else if current_tag == "Id" && started_at.is_none() {
                    started_at = DateTime::parse_from_rfc3339(&text)
                        .ok()
                        .map(|d| d.with_timezone(&Utc));
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(BlazeError::Xml(e.to_string())),
            _ => {}
        }
        buf.clear();
    }

    if trackpoints.is_empty() {
        return Err(BlazeError::Xml("TCX file contains no trackpoints".into()));
    }

    let distance_m = trackpoints
        .iter()
        .filter_map(|p| p.distance_m)
        .fold(0.0, f64::max);
    let duration_s = trackpoints.last().map(|p| p.elapsed_s).unwrap_or(0.0);
    let duration_ms = (duration_s * 1000.0).round() as u64;
    let hrs: Vec<u64> = trackpoints
        .iter()
        .filter_map(|p| p.hr.map(|h| h as u64))
        .collect();
    let avg_hr = if hrs.is_empty() {
        None
    } else {
        Some((hrs.iter().sum::<u64>() / hrs.len() as u64) as u8)
    };
    let max_hr = hrs.into_iter().max().map(|v| v as u8);
    let avg_speed_mps = if duration_s > 0.0 && distance_m > 0.0 {
        Some(distance_m / duration_s)
    } else {
        None
    };

    let splits_km = compute_splits(&trackpoints, 1000.0);
    let splits_mi = compute_splits(&trackpoints, 1609.344);

    Ok(ParsedActivity {
        started_at,
        name: fallback_name.to_string(),
        sport,
        subsport: "generic".into(),
        duration_ms,
        elapsed_ms: duration_ms,
        distance_m,
        avg_hr,
        max_hr,
        avg_speed_mps,
        ascent_m: None,
        descent_m: None,
        calories: None,
        trackpoints,
        laps: Vec::new(),
        splits_km,
        splits_mi,
        step_compliance: Vec::new(),
        has_workout: false,
    })
}

/// Import a GPX 1.1 file with optional TrackPointExtension heart rate and cadence.
pub fn import_gpx(xml: &str, fallback_name: &str) -> Result<ParsedActivity> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);

    let mut name: Option<String> = None;
    let mut sport = "running".to_string();
    let mut in_trk = false;
    let mut trackpoints: Vec<TrackPoint> = Vec::new();
    let mut current_tp: Option<TrackPoint> = None;
    let mut current_tag = String::new();
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let raw = String::from_utf8_lossy(e.name().as_ref()).to_string();
                let local = raw.rsplit(':').next().unwrap_or(&raw).to_string();
                if local == "trk" {
                    in_trk = true;
                } else if local == "trkpt" {
                    let mut lat = None;
                    let mut lon = None;
                    for attr in e.attributes().flatten() {
                        match attr.key.as_ref() {
                            b"lat" => lat = String::from_utf8_lossy(&attr.value).parse().ok(),
                            b"lon" => lon = String::from_utf8_lossy(&attr.value).parse().ok(),
                            _ => {}
                        }
                    }
                    current_tp = Some(TrackPoint {
                        timestamp: None,
                        elapsed_s: trackpoints.len() as f64,
                        lat,
                        lon,
                        distance_m: None,
                        speed_mps: None,
                        altitude_m: None,
                        hr: None,
                        cadence: None,
                    });
                }
                current_tag = local;
            }
            Ok(Event::Empty(e)) => {
                let raw = String::from_utf8_lossy(e.name().as_ref()).to_string();
                let local = raw.rsplit(':').next().unwrap_or(&raw);
                if local == "trkpt" {
                    let mut lat = None;
                    let mut lon = None;
                    for attr in e.attributes().flatten() {
                        match attr.key.as_ref() {
                            b"lat" => lat = String::from_utf8_lossy(&attr.value).parse().ok(),
                            b"lon" => lon = String::from_utf8_lossy(&attr.value).parse().ok(),
                            _ => {}
                        }
                    }
                    trackpoints.push(TrackPoint {
                        timestamp: None,
                        elapsed_s: trackpoints.len() as f64,
                        lat,
                        lon,
                        distance_m: None,
                        speed_mps: None,
                        altitude_m: None,
                        hr: None,
                        cadence: None,
                    });
                }
            }
            Ok(Event::End(e)) => {
                let raw = String::from_utf8_lossy(e.name().as_ref()).to_string();
                let local = raw.rsplit(':').next().unwrap_or(&raw);
                if local == "trkpt" {
                    if let Some(tp) = current_tp.take() {
                        trackpoints.push(tp);
                    }
                } else if local == "trk" {
                    in_trk = false;
                }
                current_tag.clear();
            }
            Ok(Event::Text(t)) => {
                let text = t
                    .unescape()
                    .map_err(|e| BlazeError::Xml(e.to_string()))?
                    .into_owned();
                if let Some(ref mut tp) = current_tp {
                    match current_tag.as_str() {
                        "time" => {
                            tp.timestamp = DateTime::parse_from_rfc3339(&text)
                                .ok()
                                .map(|d| d.with_timezone(&Utc));
                        }
                        "ele" => tp.altitude_m = text.parse().ok(),
                        "hr" => {
                            tp.hr = text
                                .parse::<f64>()
                                .ok()
                                .map(|v| v.round().clamp(0.0, 255.0) as u8)
                        }
                        "cad" => {
                            tp.cadence = text
                                .parse::<f64>()
                                .ok()
                                .map(|v| v.round().clamp(0.0, 255.0) as u8)
                        }
                        _ => {}
                    }
                } else if in_trk {
                    match current_tag.as_str() {
                        "name" if name.is_none() && !text.trim().is_empty() => {
                            name = Some(text.trim().to_string());
                        }
                        "type" if !text.trim().is_empty() => {
                            sport = text.trim().to_lowercase();
                        }
                        _ => {}
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(BlazeError::Xml(e.to_string())),
            _ => {}
        }
        buf.clear();
    }

    if trackpoints.is_empty() {
        return Err(BlazeError::Xml("GPX file contains no trackpoints".into()));
    }

    let started_at = trackpoints.iter().find_map(|p| p.timestamp);
    let mut cum_dist = 0.0f64;
    let mut ascent_m = 0.0f64;
    let mut descent_m = 0.0f64;
    let mut prev_pos: Option<(f64, f64, f64)> = None;
    let mut prev_alt: Option<f64> = None;

    for (idx, tp) in trackpoints.iter_mut().enumerate() {
        if let (Some(t), Some(s)) = (tp.timestamp, started_at) {
            tp.elapsed_s = (t - s).num_milliseconds().max(0) as f64 / 1000.0;
        } else {
            tp.elapsed_s = idx as f64;
        }

        if let (Some(lat), Some(lon)) = (tp.lat, tp.lon) {
            if let Some((plat, plon, ptime)) = prev_pos {
                let d = haversine_m(plat, plon, lat, lon);
                if (0.0..5_000.0).contains(&d) {
                    cum_dist += d;
                    let dt = tp.elapsed_s - ptime;
                    if dt > 0.1 {
                        tp.speed_mps = Some(d / dt);
                    }
                }
            }
            prev_pos = Some((lat, lon, tp.elapsed_s));
        }
        tp.distance_m = Some(cum_dist);

        if let Some(alt) = tp.altitude_m {
            if let Some(pa) = prev_alt {
                let diff = alt - pa;
                if diff > 0.5 && diff < 200.0 {
                    ascent_m += diff;
                } else if diff < -0.5 && diff > -200.0 {
                    descent_m += -diff;
                }
            }
            prev_alt = Some(alt);
        }
    }

    let duration_s = trackpoints.last().map(|p| p.elapsed_s).unwrap_or(0.0);
    let duration_ms = (duration_s * 1000.0).round() as u64;
    let hrs: Vec<u64> = trackpoints
        .iter()
        .filter_map(|p| p.hr.map(|h| h as u64))
        .collect();
    let avg_hr = if hrs.is_empty() {
        None
    } else {
        Some((hrs.iter().sum::<u64>() / hrs.len() as u64) as u8)
    };
    let max_hr = hrs.into_iter().max().map(|v| v as u8);
    let avg_speed_mps = if duration_s > 0.0 && cum_dist > 0.0 {
        Some(cum_dist / duration_s)
    } else {
        None
    };

    let splits_km = compute_splits(&trackpoints, 1000.0);
    let splits_mi = compute_splits(&trackpoints, 1609.344);

    Ok(ParsedActivity {
        started_at,
        name: name.unwrap_or_else(|| fallback_name.to_string()),
        sport,
        subsport: "generic".into(),
        duration_ms,
        elapsed_ms: duration_ms,
        distance_m: cum_dist,
        avg_hr,
        max_hr,
        avg_speed_mps,
        ascent_m: if ascent_m > 0.0 { Some(ascent_m) } else { None },
        descent_m: if descent_m > 0.0 {
            Some(descent_m)
        } else {
            None
        },
        calories: None,
        trackpoints,
        laps: Vec::new(),
        splits_km,
        splits_mi,
        step_compliance: Vec::new(),
        has_workout: false,
    })
}
