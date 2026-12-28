# Wellness & Health Connect Setup Guide

Blaze acts as your local **source of truth** for daily wellness metrics:

- **Weight & body fat** (eufy Life, Withings, smart scales via Health Connect)
- **Sleep duration** (RingConn, Withings, Wear OS via Health Connect)
- **Resting heart rate, HRV, SpO2, respiratory rate**
- **Daily steps** (automatically deduplicated per source so Phone + Watch + MobileTrack never double-count)
- **Nutrition & hydration** (Cronometer CSV exports)

Android Health Connect stores data strictly on-device with no cloud OAuth API. Blaze reads scheduled local exports and optionally pushes selected categories outbound to **Intervals.icu**.

---

## 1. Automate Daily Android Health Connect Exports (Android 14+)

1. Open your phone's **Settings** app and search for **Health Connect** (the fastest route across brands). Alternatively, go to:
   - **Pixel / standard Android:** **Settings → Security and privacy → Privacy controls → Health Connect**
   - **Samsung Galaxy (One UI):** **Settings → Google services → All services → Health Connect** (or search within **Security and privacy**)
2. Tap **Manage data → Backup and restore → Scheduled export**.
3. Turn **Scheduled export** on, choose a frequency (**Daily**, **Weekly**, or **Monthly**), and tap **Next**.
4. Choose a compatible cloud storage app installed on your device (such as **Google Drive**). If none are listed, Android will prompt you to install one from Google Play.
5. Select the folder inside that cloud app, optionally rename the file (by default it is `Health Connect.zip`), and tap **Save**.
6. On your Mac or PC, sync/mirror that cloud storage folder locally (for example, with **Google Drive for Desktop**).
7. In Blaze, open **Wellness → Setup & Sync**:
   - Click **Browse** next to **Watched Export Folder** and select the mirrored folder on your computer.
   - Check **Auto-scan watched folder when syncing** (or click **Scan Folder** anytime).
   - Click **Save Settings**.

Health Connect creates a `.zip` containing `health_connect_export.db` (SQLite). Blaze reads it safely into a temporary file, merges metrics into `wellness_daily` without overwriting unrelated fields on the same day, and cleans up the temp file immediately.

### Practical Notes

- **No manual trigger & variable timing:** Health Connect has no on-demand "Export now" button. The daily job runs via Android's WorkManager, so it triggers at varying times each day rather than a fixed hour.
- **Unencrypted database:** The exported `Health Connect.zip` contains an unencrypted SQLite database, so only point it at cloud storage you trust.
- **Health records excluded:** Export and import of clinical health records isn't supported, and turning off **Scheduled export** does not delete previously saved `.zip` files from your cloud storage.
- **Syncthing or local-only files:** Skip Health Connect's built-in backup and use a third-party app that reads Health Connect and writes to a folder you pick via Android's Storage Access Framework (for example, **Health.md** or **Health Data Export**). Note that those apps output formats like CSV/JSON/Markdown rather than the native `Health Connect.zip`.

---

## 2. Import Historical Data from Google Takeout

To bring in years of past Google Health / Fit data:

1. Request a **Google Takeout** export containing **Google Health** (which replaced Fitbit in May 2026). If you have older Google Fit history, select legacy **Fit** as well since they are separate Takeout products.
2. Download and extract the archive within about **7 days** before the link expires (or keep the `.zip` file).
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

1. On the **Cronometer website** (not the mobile app), go to **Account settings → Export Data**.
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
