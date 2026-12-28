//! Built-in fallback `blaze_manifest.json` definitions for first-party Blaze watch apps.
//!
//! Used when an app has been installed/sideloaded to `/Apps/<Folder>/` before the user has
//! launched it once on the watch (so the watch app hasn't written `blaze_manifest.json` yet).

const BLAZE_WORKOUT_MANIFEST_JSON: &str = r#"{
  "schema_version": 2,
  "app_id": "354103FD0F33AA9C",
  "name": "Blaze Workout",
  "category": "sport",
  "icon": "dumbbell",
  "accent": "amber",
  "streams": [],
  "widgets": [],
  "routine_builder": {
    "output_path": "routines.json",
    "output_format": "routines_v1",
    "max_routines": 5,
    "max_items_per_routine": 24,
    "max_bytes": 8192,
    "min_duration_s": 5,
    "max_duration_s": 600,
    "allow_custom_items": true,
    "allow_repeat_blocks": true,
    "step_fields": ["sets", "reps", "rest_s", "duration_s"],
    "catalog": [
      { "id": "dumbbell_seated_military_press", "name": "Dumbbell Seated Military Press", "category": "Upper Body", "default_reps": 12, "default_rest_s": 45, "bilateral": false },
      { "id": "dumbbell_lateral_raise", "name": "Dumbbell Lateral Raise", "category": "Upper Body", "default_reps": 10, "default_rest_s": 30, "bilateral": false },
      { "id": "band_pull_apart", "name": "Band Pull Apart", "category": "Upper Body", "default_reps": 10, "default_rest_s": 30, "bilateral": false },
      { "id": "tricep_dips", "name": "Tricep Dips", "category": "Upper Body", "default_reps": 10, "default_rest_s": 30, "bilateral": false },
      { "id": "push_up_to_side_plank", "name": "Push Up to Side Plank", "category": "Upper Body", "default_reps": 10, "default_rest_s": 45, "bilateral": true },
      { "id": "dumbbell_row", "name": "Dumbbell Row", "category": "Upper Body", "default_reps": 10, "default_rest_s": 45, "bilateral": true },
      { "id": "push_up", "name": "Push Up", "category": "Upper Body", "default_reps": 12, "default_rest_s": 45, "bilateral": false },
      { "id": "goblet_squat", "name": "Goblet Squat", "category": "Lower Body", "default_reps": 12, "default_rest_s": 60, "bilateral": false },
      { "id": "romanian_deadlift", "name": "Romanian Deadlift", "category": "Lower Body", "default_reps": 10, "default_rest_s": 60, "bilateral": false },
      { "id": "bulgarian_split_squat", "name": "Bulgarian Split Squat", "category": "Lower Body", "default_reps": 10, "default_rest_s": 45, "bilateral": true },
      { "id": "single_leg_calf_raise", "name": "Single-Leg Calf Raise", "category": "Lower Body", "default_reps": 15, "default_rest_s": 30, "bilateral": true },
      { "id": "glute_bridge", "name": "Glute Bridge", "category": "Lower Body", "default_reps": 12, "default_rest_s": 45, "bilateral": false },
      { "id": "lunge", "name": "Reverse Lunge", "category": "Lower Body", "default_reps": 10, "default_rest_s": 45, "bilateral": true },
      { "id": "step_up", "name": "Step Up", "category": "Lower Body", "default_reps": 10, "default_rest_s": 45, "bilateral": true },
      { "id": "kettlebell_swing", "name": "Kettlebell Swing", "category": "Lower Body", "default_reps": 15, "default_rest_s": 45, "bilateral": false },
      { "id": "wall_sit", "name": "Wall Sit", "category": "Lower Body", "default_duration_s": 45, "default_rest_s": 45, "bilateral": false },
      { "id": "plank", "name": "Plank", "category": "Core", "default_duration_s": 45, "default_rest_s": 30, "bilateral": false },
      { "id": "side_plank", "name": "Side Plank", "category": "Core", "default_duration_s": 30, "default_rest_s": 30, "bilateral": true },
      { "id": "dead_bug", "name": "Dead Bug", "category": "Core", "default_reps": 10, "default_rest_s": 30, "bilateral": true },
      { "id": "bird_dog", "name": "Bird Dog", "category": "Core", "default_reps": 10, "default_rest_s": 30, "bilateral": true }
    ]
  }
}"#;

const INDOOR_RIDE_MANIFEST_JSON: &str = r#"{
  "schema_version": 2,
  "app_id": "9E24947B7C5CF7D7",
  "name": "Indoor Ride",
  "category": "sport",
  "icon": "bike",
  "accent": "teal",
  "streams": [],
  "widgets": [],
  "routine_builder": {
    "output_path": "routines.json",
    "output_format": "routines_v1",
    "max_routines": 8,
    "max_items_per_routine": 32,
    "max_bytes": 8192,
    "min_duration_s": 10,
    "max_duration_s": 3600,
    "allow_custom_items": true,
    "allow_repeat_blocks": true,
    "step_fields": ["duration_s", "hr_zone"],
    "catalog": [
      { "id": "warmup", "name": "Warmup", "category": "Warmup & Cool", "default_duration_s": 300, "default_hr_zone": 1, "bilateral": false },
      { "id": "zone_2_endurance", "name": "Zone 2 Endurance", "category": "Aerobic", "default_duration_s": 600, "default_hr_zone": 2, "bilateral": false },
      { "id": "sweet_spot", "name": "Sweet Spot", "category": "Threshold", "default_duration_s": 600, "default_hr_zone": 3, "bilateral": false },
      { "id": "threshold", "name": "Threshold", "category": "Threshold", "default_duration_s": 480, "default_hr_zone": 4, "bilateral": false },
      { "id": "vo2_max", "name": "VO2 Max", "category": "Intervals", "default_duration_s": 240, "default_hr_zone": 5, "bilateral": false },
      { "id": "sprint", "name": "Sprint", "category": "Intervals", "default_duration_s": 30, "default_hr_zone": 5, "bilateral": false },
      { "id": "recovery_spin", "name": "Recovery Spin", "category": "Recovery", "default_duration_s": 180, "default_hr_zone": 1, "bilateral": false },
      { "id": "cooldown", "name": "Cooldown", "category": "Warmup & Cool", "default_duration_s": 300, "default_hr_zone": 1, "bilateral": false }
    ]
  }
}"#;

/// Returns a built-in `blaze_manifest.json` payload for known first-party watch folders.
pub fn builtin_manifest_for_folder(folder: &str) -> Option<&'static str> {
    if folder.eq_ignore_ascii_case("BlazeWorkout") {
        Some(BLAZE_WORKOUT_MANIFEST_JSON)
    } else if folder.eq_ignore_ascii_case("IndoorRide") {
        Some(INDOOR_RIDE_MANIFEST_JSON)
    } else {
        None
    }
}
