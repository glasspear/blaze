pub mod activity_reader;
pub mod crc;
pub mod exporters;
pub mod gps_repair;
pub mod model;
pub mod workout_reader;
pub mod workout_writer;

pub use activity_reader::{is_valid_workout_fit, parse_activity_fit};
pub use exporters::{export_gpx, export_tcx, import_gpx, import_tcx};
pub use gps_repair::{
    detect_gps_anomalies, repair_activity_gps, GpsAnomalyReport, GpsRepairResult,
};
pub use model::*;
pub use workout_reader::decode_workout;
pub use workout_writer::{encode_workout, encode_workout_with_timestamp, validate_program};
