# Blaze Roadmap

All phases target **stock UNA Watch firmware** — zero firmware flashing required.

## Shipped (Current on `main` & Rolling `dev` Releases)
- **USB Mass Storage & Wireless BLE FTS (`0xFEBB`) Sync:** `WatchTransport` abstraction supporting safe USB exFAT writes (CRC32 verification, AppleDouble cleanup, `diskutil eject`) and wireless BLE FTS v4/v5 windowed read/write + `0x70 DIGEST` verification.
- **Intervals.icu Bidirectional Sync:** Planned & recent past workouts (`:/Workouts/Schedule/YYYY-MM-DD.fit` & `:/Workouts/`), activity uploads, and historical backfill with Strava-restricted stub detection.
- **Smashrun Integration:** User-level access token auth (API Explorer) & optional custom OAuth 2.0, full history import (upgrading summary stubs in place), HTTP 429 rate-limit handling, and running-only FIT upload guard.
- **Monthly & Weekly Training Calendar:** Dedicated `Calendar` tab combining completed activities, provider-agnostic planned workouts (cached locally in SQLite for offline display), Monday/Sunday week start, weekly volume totals, sport filtering, generic daily Watch App metric overlays (e.g., Mend score pills), and a side preview drawer.
- **Shoe & Gear Mileage Tracker:** Dedicated `Gear` tab for shoes, bikes, and other gear with initial distance offsets, retirement targets, wear progress bars (amber at 80%, red at 100%), active/retired filtering, granular default sport auto-assignment (Road Running vs. Trail Running, Cycling, Hiking/Walking, Other), and single-gear assignment on Activity Detail.
- **HR & Pace Zone Distribution:** Configurable 5-zone HR (Max HR % / LTHR % presets) and running Pace (Threshold Pace preset) thresholds in Settings with optional Intervals.icu pull, per-activity Time in Zones bars, and a collapsible 7d / 30d / 90d aggregate Zone Distribution summary with Easy / Moderate / Hard intensity balance on Activities.
- **Local Activity Archive, Bulk Import & Viewer:** SQLite + raw `.fit` vault, keyless Esri ArcGIS route maps (dark & light themes), HR & pace charts, splits, laps, step compliance, bulk `.zip`/Strava/folder/`.fit`/`.tcx`/`.gpx`/`.gz` import, and FIT/GPX/TCX export.
- **Blaze Companion Protocol v1 (Watch App Dashboards):** Auto-discovery and trend dashboards (`kpi_row`, `state_strip`, `line_chart`, `bar_chart`, `quadrant`, `calendar_heatmap`, `table`) plus CSV/JSON export for third-party UNA Watch apps (e.g., Mend recovery & training load).
- **USB Serial Dev Tools:** Pure Rust `dev` console client (`dev apps`, `dev launch/stop`, `dev mem`, live logs, safe `.uapp` sideloader).
- **Desktop Polish & CI/CD:** Dark/Light/System themes + 6 accent schemes, owner-only `0600` local `SecretStore`, Launch at Login, auto-sync on USB plug-in, cross-platform CI (macOS, Linux, Windows), and automated rolling `dev` / `v*` GitHub Releases.
- **RunGo Routes, Offline OSM Maps & Turn-by-Turn (`Blaze Run`):** Dedicated `Routes` tab importing RunGo TCX (preserving custom `<CoursePoint>` turn prompts) and GPX courses, Overpass API OSM road/trail/waterway corridor caching with offline fallback, automatic turn cue synthesis with street names, compact binary `.uroute` v1 compiler & CRC32-checked USB/BLE sync to `/Apps/SharedData/routes/`, paired with the `Blaze Run` companion watch app (`C50AB15D9FDC197B`, forked from `una-sdk/Examples/Apps/RunLVGL`) featuring heading-up vector maps, turn & off-course popups, Auto-Zoom + manual override, and silent-by-default buzzer with distinct haptic turn patterns.

## P1 — Training Hub Analytics & Providers
- **Interactive Hover-Linked Map, Elevation & Interval Slicing** ([#27](https://github.com/glasspear/blaze/issues/27)) — Synced map cursor on chart hover, elevation profile, and drag-select interval stats.
- **Personal Records & Best Efforts** ([#29](https://github.com/glasspear/blaze/issues/29)) — Moving-window fastest 1K / 1 mi / 5K / 10K / Half / Marathon, Longest Run, and Biggest Climb (All-Time & Yearly).
- **TrainAsONE Provider** ([#8](https://github.com/glasspear/blaze/issues/8)) — Implement `TrainAsOneProvider` behind the existing `TrainingProvider` trait.
- **Intervals.icu Wellness Sync via Companion Protocol** ([#15](https://github.com/glasspear/blaze/issues/15)) — Push recovery/wellness fields declared in a watch app's `wellness_map` (e.g., Mend) to Intervals.icu.

> **Note on Readiness / Fitness & Fatigue:** Training load (ATL/CTL) and recovery trends are already surfaced in Blaze via companion watch apps such as **Mend** using the [Blaze Companion Protocol](BLAZE_APP_PROTOCOL.md), avoiding duplicated models.

## P2 — Custom Data Screens & Activity Profiles ([#9](https://github.com/glasspear/blaze/issues/9))
- Sideloaded configurable LVGL Run `.uapp` reading `profiles.json`
- Drag-and-drop Data Screen Designer in Blaze with 240x240 ABGR2222 preview

## P3 — Data-Driven Custom Watch Face ([#11](https://github.com/glasspear/blaze/issues/11))
- Single sideloaded `APP_TYPE "Clockface"` `.uapp` reading `face.json`
- Watch Face Designer tab in Blaze (tweak layouts, colors, and data slots without recompiling)
