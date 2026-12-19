# Blaze Roadmap

All phases target **stock UNA Watch firmware** — zero firmware flashing required.

## P0 — Core Desktop App (Current)
- USB Mass Storage transport (`WatchTransport` trait, safe exFAT writes, CRC32 check, `diskutil eject`)
- Intervals.icu bidirectional sync (planned workouts -> `:/Workouts/Schedule/YYYY-MM-DD.fit` & `:/Workouts/`; completed activities -> local vault + Intervals.icu upload)
- Completed activity archive & viewer (SQLite + raw `.fit` vault, Leaflet map, HR/pace charts, splits, step compliance, FIT/GPX/TCX export, FIT/TCX import)
- USB Serial Dev Tools (`dev`, `dev apps`, `dev launch/stop`, `dev mem`, `dev log`, safe `.uapp` sideloading)

## P1 — Wireless BLE Sync & TrainAsONE
- Implement `BleFtsTransport` over UNA's BLE File Transfer Service (`0xFEBB`, `ADAF0001`/`ADAF0002`, protocol v4 + v5 windowed read/write + `0x70 DIGEST` CRC32)
- Implement `TrainAsOneProvider` behind the existing `TrainingProvider` trait

## P2 — Custom Data Screens & Activity Profiles
- Sideloaded configurable LVGL Run `.uapp` reading `profiles.json`
- Drag-and-drop Data Screen Designer in Blaze with 240x240 ABGR2222 preview

## P3 — RunGo Routes, Offline OSM Maps & Turn-by-Turn
- Import RunGo TCX (preserving custom `<CoursePoint>` turn prompts) and GPX
- Local OpenStreetMap road corridor clipping into compact binary `.uroute` files in `/Apps/SharedData/routes/`
- Heading-up route map + directional buzzer/vibro turn cues in the custom Run `.uapp`

## P4 — Data-Driven Custom Watch Face
- Single sideloaded `APP_TYPE "Clockface"` `.uapp` reading `face.json`
- Watch Face Designer tab in Blaze (no recompilation needed to tweak layouts/colors/slots)
