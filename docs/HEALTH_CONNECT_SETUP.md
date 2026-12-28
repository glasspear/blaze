# Wellness & Health Connect Setup Guide

Blaze acts as your local **source of truth** for daily wellness metrics:

- **Weight & body fat** (eufy Life, Withings, smart scales via Health Connect)
- **Sleep duration** (RingConn, Withings, Wear OS via Health Connect)
- **Resting heart rate, HRV, SpO2, respiratory rate**
- **Daily steps** (automatically deduplicated per source so Phone + Watch + MobileTrack never double-count)
- **Nutrition & hydration** (Cronometer CSV exports)

Android Health Connect stores data strictly on-device with no cloud OAuth API. Blaze reads scheduled local exports and optionally pushes selected categories outbound to **Intervals.icu**.

---

## 1. Automate Daily Android Health Connect Exports

1. On your Android phone, open **Settings → Security & privacy → Privacy controls → Health Connect → Manage data → Backup & restore → Schedule export**.
2. Turn on **Scheduled export** and set the frequency to **Daily**.
3. Choose a folder that syncs to your computer:
   - **Google Drive** (with Google Drive for Desktop mirroring that folder locally), **or**
   - **Syncthing** (peer-to-peer, no cloud required), **or**
   - **OneDrive / Dropbox / iCloud-synced folder**.
4. In Blaze, open **Wellness → Setup & Sync**:
   - Click **Browse** next to **Watched Export Folder** and select the mirrored folder on your computer.
   - Check **Auto-scan watched folder when syncing** (or click **Scan Folder** anytime).
   - Click **Save Settings**.

Health Connect creates a `.zip` containing `health_connect_export.db` (SQLite). Blaze reads it safely into a temporary file, merges metrics into `wellness_daily` without overwriting unrelated fields on the same day, and cleans up the temp file immediately.

---

## 2. Import Historical Data from Google Takeout

To bring in years of past Google Health / Fit data:

1. Request a **Google Takeout** export containing **Google Health** (or **Fit**).
2. Extract the archive (or keep the `.zip` file).
3. In Blaze, open **Wellness**:
   - Click **Import Folder** and select the extracted `Takeout` or `Google Health` folder, **or**
   - Click **Import File** and select the `.zip`.

Recognized Takeout CSVs:
- `Physical Activity_GoogleData/Weight/weight.csv`
- `Physical Activity_GoogleData/Body Fat/body_fat_*.csv`
- `Physical Activity_GoogleData/Daily Resting Heart Rate/*.csv` & `Resting Heart Rate/*.csv`
- `Health Fitness Data_GoogleData/UserSleeps_*.csv`
- `Physical Activity_GoogleData/Daily Oxygen Saturation/*.csv`
- `Physical Activity_GoogleData/Daily Respiratory Rate/*.csv`
- `Physical Activity_GoogleData/Steps/steps_*.csv`

---

## 3. Import Nutrition from Cronometer

Cronometer has no native Intervals.icu integration, so Blaze imports its CSV exports directly:

1. In Cronometer (web or app), go to **Settings → Account → Export Data**.
2. Download **Daily Summary** (`dailysummary.csv`) and optionally **Biometrics** (`biometrics.csv`).
3. In Blaze, open **Wellness → Import File** and select the CSV.

---

## 4. Optional: Two-Way Sync with Intervals.icu

By default, Blaze stays **local only**. To push wellness data to Intervals.icu:

1. Add your **Intervals.icu API Key** in **Settings**.
2. Open **Wellness → Setup & Sync**.
3. Change **Outbound Push Target** from **Local only** to **Intervals.icu**.
4. Choose which categories to push:
   - Weight / Body Fat
   - Sleep
   - RHR / HRV / SpO2
   - Steps
   - Nutrition
5. Optionally enable **Auto-push new/updated days after import**, then click **Save Settings**.
6. Click **Push to Intervals.icu** to send any new or updated days (`PUT /api/v1/athlete/{id}/wellness/{YYYY-MM-DD}`). Unchanged days are skipped automatically.

To backfill existing Intervals.icu wellness data into Blaze, click **Pull 90d from Intervals.icu** inside **Setup & Sync**.
