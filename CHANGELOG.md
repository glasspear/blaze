# Changelog

All notable changes to Blaze are documented in this file.

## [Unreleased]

## [0.4.0-beta-6] - 2026-12-31

### Changed
- Simplified the Blaze Run designer to a 1:1 set of six fixed run types (Road, Trail, Track, Indoor Track, Treadmill, Race). Existing saved layouts migrate automatically.

### Fixed
- Skip empty zero-second activity stubs during Intervals.icu and Smashrun auto-uploads. You can still force an upload manually from the activity view.
- Show sync error details right in the sync toast when any error happens.

## [0.4.0-beta-5] - 2026-12-31

### Added
- `Indoor Track (GPS off)` run type and `Laps` data field in Blaze Run Profile Designer to match Blaze Run v0.2.5.

## [0.4.0-beta-4] - 2026-12-29

### Added
- Automatic climb detection and `.uroute` v2 format with embedded elevation profile and climb segments for Blaze Run Climb View.
- Course Pacing and Aid-Station Planner in Routes with Minetti grade-adjusted pacing and route checkpoints.
- Track default preset in Blaze Run Profile Designer (6 profiles max) with per-profile Revert and Restore Default Profiles actions.

### Improved
- Replaced HTML5 drag-and-drop with pointer-events drag-and-drop in the Blaze Run data screen designer and cleaned up the two-row header layout.
- Plain-English copy pass across UI views, removing em-dashes and en-dashes and shortening labels.

## [0.4.0-beta-3] - 2026-12-29

### Added
- Custom item support in `flat_items_id_sec` routine serialization for Stretching custom stretches.
- Run Type selector (`Road`, `Trail`, `Track`, `Treadmill`) and default Treadmill preset (with GPS/map off) in Blaze Run Profile Designer.

### Fixed
- Match `RoutineBuilder` payload byte estimate to custom `flat_items_id_sec` items and guard all-digit custom item IDs.
- Record `EMPTY` checkpoint when syncing empty `routines_v1` apps so cleared routines no longer stay stuck in pending sync.
- Renamed `includeUpdaterJson` to `uploadUpdaterJson` in the release workflow for `tauri-apps/tauri-action@v1`.

## [0.4.0-beta-2] - 2026-12-29

### Added
- Sync UNA Watch (Mend) resting heart rate and fallback sleep automatically into Wellness, while preserving existing external metrics such as Withings sleep.
- Direct `.db` file import and read-only SQLite access in the Health Connect importer, with the zip entry limit raised to 4 GB.
- Built-in Indoor Ride watch app manifest and HR zone target support in Routine Builder.

### Improved
- Visible dots on sparse Weight and Resting Heart Rate charts in Wellness.
- Mirror Blaze Sundial preferences into `app_config.json` on watch sync.
- Updated Android 14+ Health Connect, Google Takeout, and Cronometer setup instructions.
- Updated Cargo dependencies and bumped the release pipeline to `tauri-apps/tauri-action@v1`.

## [0.4.0-beta-1] - 2026-12-28

### Added
- Blaze Sundial watch face integration and visual Watch Face Designer under Watch -> Blaze Sundial with 5 styles (Sundial, Peak Stacked, Minimal, Trail, Analog), dark/daylight themes, active preset indicator, and customizable Data Fields.
- Time-of-day solar color palettes (Dawn, Morning, Midday, Sunset, Night), auto day/night theme (07:00-19:00), and a live Time-of-Day Preview Scrubber.
- Peak Stacked monochrome data-type icons with a toggle between icons and aligned dots, plus top badge support when the 5th slot is set to any metric other than Battery.
- Discoverable optional hourly cuckoo chime (3-tap knock on the preview dial or quiet bell icon).
- In-app Feedback & Support card in Settings with Report Bug, Suggest Feature, and Copy Diagnostics (sanitized, no secrets or local paths).
- In-app What's New release notes viewer in Settings -> App Updates.

### Improved
- Hardened Linux USB mass-storage detection (`/mnt`, `LOGNAME` fallback, `/proc/mounts` octal-unescaped scanning) and `udisksctl` unmount fallback.
- Added Linux notes to README troubleshooting.
- Lazy-loaded Watch Face Designer and Run Profile Designer chunks for faster startup.

## [0.3.0-beta-1] - 2026-12-26

### Added
- Visual Blaze Run Data Screen Designer under Watch -> Blaze Run with live 240x240 ABGR2222 watch preview and sync.
- Blaze Wellness Hub plugin for Android Health Connect, Google Takeout, Cronometer CSV, and Intervals.icu wellness sync.
- Athlete Profile in Settings with kg/lb and cm/ft toggles, activity calorie estimates, and Daily Energy / TDEE card on Dashboard.
- Garmin Connect-style pending watch sync queue and offline workout queueing.
- Plugin Host v1 and Weather & What to Wear plugin with local weather station support.

### Improved
- Past scheduled watch workouts and plan items are pruned automatically after the current day.
- Disconnected providers are excluded from the pending watch sync count.

## [0.2.0-beta-3] - 2026-12-25

### Added
- GPS anomaly warning banner and reversible Fix GPS repair tool on Activities.
- Auto-removal of completed scheduled workouts and edit/remove controls in the exercise catalog.
- Reorder superset steps and Reps + Weight vs Hold modes in Routine Builder.

### Fixed
- Fixed Mend quadrant tooltip/labels in dark mode, unified Plan headers and import locations, and enabled automatic routine syncing.
- Scoped custom exercises to compatible apps and sorted exercise lists alphabetically.

## [0.2.0-beta-2] - 2026-12-23

### Added
- Blaze Workout companion support and auto-discovery in Watch -> Blaze Apps.
- Everfit PDF and text workout importer with Training program export.
- Native Visual Run Workout Builder and declarative App Routine Builder with repeat blocks.
- Personal Records & Best Efforts scanner with PR badges and exclude-from-PR toggle.
- Trail & Injury-Aware Metrics (GAP, weekly vertical gain, load ramp).
- Friendly default activity names with inline renaming.
- TrainAsONE calendar feed provider with workout cleanup option on disconnect.

### Improved
- Calm & decluttered 6-pillar navigation redesign with master-detail Activities, Plan and Watch hubs, and Settings dev mode toggle.
- Hover-linked activity map, elevation profile, slice stats, and external links.
- Zone Distribution moved cleanly below the activities list on the Activities tab.
- Lazy-loaded Blaze Apps catalog for faster startup.

## [0.2.0-beta-1] - 2026-12-19

### Added
- Built-in in-app updater with Beta and Stable release channels.
- Live Strava ZIP import progress and feedback.
- Collapsible sidebar navigation categories with Blaze Apps placed at the bottom.

### Fixed
- Sync reliability fix and normalized select/input heights across Gear and forms.
