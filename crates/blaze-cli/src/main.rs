use std::path::PathBuf;
use std::time::Duration;

use blaze_core::apps::{export_stream_csv, export_stream_json, get_app_dashboard, list_watch_apps};
use blaze_core::archive::{import_from_path, ArchiveStore, SecretStore};
use blaze_core::providers::{
    is_smashrun_supported_sport, pull_smashrun_activities, refresh_smashrun_tokens,
    run_browser_oauth_flow, IntervalsProvider, SmashrunProvider, SmashrunTokens,
    DEFAULT_REDIRECT_PORT,
};
use blaze_core::sync_engine::{list_watch_workouts, sync_all};
use blaze_core::transport::usb_serial::{install_uapp_to_drive, WatchSerial};
use blaze_core::transport::{
    detect_watch_volume, scan_ble_watches, BleFtsTransport, UsbMassStorageTransport, WatchTransport,
};
use chrono::Local;
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "blaze", about = "Companion CLI for UNA Watch (stock firmware)")]
struct Cli {
    #[command(subcommand)]
    cmd: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Show watch USB drive and serial status
    Status,
    /// Run full sync (pull activities, upload to Intervals.icu, push planned workouts)
    Sync {
        /// Optional path to watch mount point
        #[arg(long)]
        drive: Option<PathBuf>,
        /// Sync wirelessly over BLE FTS (0xFEBB)
        #[arg(long)]
        ble: bool,
        /// Optional BLE device ID
        #[arg(long)]
        device: Option<String>,
    },
    /// List workouts currently on the watch
    Workouts {
        #[arg(long)]
        drive: Option<PathBuf>,
        /// List wirelessly over BLE FTS (0xFEBB)
        #[arg(long)]
        ble: bool,
        /// Optional BLE device ID
        #[arg(long)]
        device: Option<String>,
    },
    /// Wireless Bluetooth LE commands (FTS 0xFEBB)
    Ble {
        #[command(subcommand)]
        sub: BleCmd,
    },
    /// Archive operations
    Archive {
        #[command(subcommand)]
        sub: ArchiveCmd,
    },
    /// Inspect Intervals.icu data (planned workouts & activities) without a watch
    Intervals {
        #[command(subcommand)]
        sub: IntervalsCmd,
    },
    /// Inspect and export archived Blaze Companion Protocol watch apps
    Apps {
        #[command(subcommand)]
        sub: AppsCmd,
    },
    /// Smashrun OAuth 2.0 integration (auth, pull history, upload)
    Smashrun {
        #[command(subcommand)]
        sub: SmashrunCmd,
    },
    /// USB serial developer tools (requires Developer = On)
    Dev {
        #[command(subcommand)]
        sub: DevCmd,
    },
}

#[derive(Subcommand)]
enum BleCmd {
    /// Scan for nearby UNA Watches advertising BLE FTS (0xFEBB)
    Scan {
        #[arg(long, default_value_t = 5)]
        seconds: u64,
    },
    /// Connect over BLE and show FTS version, battery, and firmware
    Info {
        #[arg(long)]
        device: Option<String>,
    },
}

#[derive(Subcommand)]
enum ArchiveCmd {
    List,
    /// Import a single file (.fit/.tcx/.gpx/.gz), a .zip archive, or a folder
    Import {
        path: PathBuf,
    },
    /// Delete summary-only remote stub rows that have no GPS/FIT/stream data
    CleanSummaries,
    /// Pull past completed activities from Intervals.icu
    PullIntervals {
        #[arg(long, default_value_t = 30)]
        days: u32,
    },
}

#[derive(Subcommand)]
enum SmashrunCmd {
    /// Save a user-level access token from the Smashrun API Explorer and verify it
    SetToken { token: String },
    /// Authenticate with Smashrun via browser OAuth 2.0
    Auth {
        #[arg(long)]
        client_id: String,
        #[arg(long)]
        client_secret: String,
    },
    /// Show Smashrun connection status
    Status,
    /// Pull full historical activities from Smashrun (upgrading summary stubs)
    Pull {
        #[arg(long, default_value_t = 90)]
        days: u32,
    },
    /// Upload an archived FIT activity to Smashrun
    Upload { activity_id: String },
}

#[derive(Subcommand)]
enum IntervalsCmd {
    /// Inspect planned workouts & completed activities from Intervals.icu
    Inspect {
        #[arg(long, default_value_t = 30)]
        days: u32,
    },
}

#[derive(Subcommand)]
enum AppsCmd {
    /// List discovered watch apps in the local archive
    List,
    /// Show manifest summary and record counts for a watch app
    Show {
        app_id: String,
        #[arg(long, default_value_t = 30)]
        days: u32,
    },
    /// Export an app stream as formula-safe CSV or JSON
    Export {
        app_id: String,
        stream: String,
        #[arg(long, default_value = "csv")]
        format: String,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        days: Option<u32>,
    },
}

#[derive(Subcommand)]
enum DevCmd {
    Info,
    Apps,
    Mem,
    Launch {
        pid: String,
    },
    Stop {
        pid: String,
    },
    Log {
        #[arg(long, default_value_t = 30)]
        seconds: u64,
    },
    Install {
        uapp: PathBuf,
        #[arg(long)]
        drive: Option<PathBuf>,
    },
}

fn load_intervals_key() -> Option<String> {
    SecretStore::open_default()
        .ok()
        .and_then(|s| s.get_intervals_api_key())
}

#[tokio::main]
async fn main() {
    let cli = Cli::parse();
    if let Err(e) = run(cli).await {
        eprintln!("Error: {e}");
        std::process::exit(1);
    }
}

async fn run(cli: Cli) -> blaze_core::Result<()> {
    match cli.cmd {
        Commands::Status => {
            let vol = detect_watch_volume();
            let ports = blaze_core::transport::usb_serial::find_watch_serial_ports();
            println!(
                "USB Drive: {}",
                vol.as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "not mounted".into())
            );
            println!(
                "USB Serial: {}",
                if ports.is_empty() {
                    "not found".into()
                } else {
                    ports.join(", ")
                }
            );
            if !ports.is_empty() {
                if let Ok(mut s) = WatchSerial::open_default(Duration::from_secs(2)) {
                    if let Ok(info) = s.dev_info() {
                        println!(
                            "Dev Mode: {} (protocol {}, firmware {})",
                            if info.developer_on { "ON" } else { "OFF" },
                            info.protocol,
                            info.firmware.unwrap_or_else(|| "unknown".into())
                        );
                    }
                }
            }
        }
        Commands::Sync { drive, ble, device } => {
            let store = ArchiveStore::open_default()?;
            let settings = store.get_settings()?;
            let provider = load_intervals_key()
                .map(|key| IntervalsProvider::new(settings.intervals_athlete_id.clone(), key));
            let today = Local::now().date_naive();

            let report = if ble {
                let transport =
                    BleFtsTransport::connect(device.as_deref(), Duration::from_secs(6))?;
                let rep = sync_all(
                    &transport,
                    &store,
                    provider
                        .as_ref()
                        .map(|p| p as &dyn blaze_core::providers::TrainingProvider),
                    today,
                )
                .await?;
                transport.disconnect();
                rep
            } else {
                let root = drive.or_else(detect_watch_volume).ok_or_else(|| {
                    blaze_core::BlazeError::WatchNotConnected(
                        "UNA Watch USB drive not mounted (try --ble for wireless sync)".into(),
                    )
                })?;
                let transport = UsbMassStorageTransport::new(root);
                sync_all(
                    &transport,
                    &store,
                    provider
                        .as_ref()
                        .map(|p| p as &dyn blaze_core::providers::TrainingProvider),
                    today,
                )
                .await?
            };
            println!("{}", serde_json::to_string_pretty(&report)?);
        }
        Commands::Workouts { drive, ble, device } => {
            let items = if ble {
                let transport =
                    BleFtsTransport::connect(device.as_deref(), Duration::from_secs(6))?;
                let res = list_watch_workouts(&transport as &dyn WatchTransport)?;
                transport.disconnect();
                res
            } else {
                let root = drive.or_else(detect_watch_volume).ok_or_else(|| {
                    blaze_core::BlazeError::WatchNotConnected(
                        "UNA Watch USB drive not mounted (try --ble for wireless sync)".into(),
                    )
                })?;
                let transport = UsbMassStorageTransport::new(root);
                list_watch_workouts(&transport)?
            };
            if items.is_empty() {
                println!("No workouts on watch.");
            } else {
                for w in items {
                    println!(
                        "{:<12} {:<28} {} steps ({})",
                        w.scheduled_date.as_deref().unwrap_or("library"),
                        w.name,
                        w.step_count,
                        w.watch_path
                    );
                }
            }
        }
        Commands::Ble { sub } => match sub {
            BleCmd::Scan { seconds } => {
                let devs = scan_ble_watches(Duration::from_secs(seconds))?;
                if devs.is_empty() {
                    println!("No UNA Watches found over BLE.");
                } else {
                    for d in devs {
                        println!(
                            "{:<28} rssi={:<5} id={}",
                            d.name,
                            d.rssi.map(|r| r.to_string()).unwrap_or_else(|| "?".into()),
                            d.id
                        );
                    }
                }
            }
            BleCmd::Info { device } => {
                let transport =
                    BleFtsTransport::connect(device.as_deref(), Duration::from_secs(6))?;
                println!("{}", serde_json::to_string_pretty(transport.info())?);
                transport.disconnect();
            }
        },
        Commands::Archive { sub } => {
            let store = ArchiveStore::open_default()?;
            match sub {
                ArchiveCmd::List => {
                    for a in store.list_activities()? {
                        println!(
                            "{:<22} {:<24} {:>6.2} km  {:>3} bpm  {}",
                            a.started_at.as_deref().unwrap_or("--"),
                            a.name,
                            a.distance_m / 1000.0,
                            a.avg_hr.unwrap_or(0),
                            if a.uploaded_intervals { "[synced]" } else { "" }
                        );
                    }
                }
                ArchiveCmd::Import { path } => {
                    let rep = import_from_path(&store, &path)?;
                    println!("{}", serde_json::to_string_pretty(&rep)?);
                }
                ArchiveCmd::CleanSummaries => {
                    let deleted = store.delete_summary_only_activities()?;
                    println!("Deleted {deleted} summary-only activity stub(s).");
                }
                ArchiveCmd::PullIntervals { days } => {
                    let key = load_intervals_key().ok_or_else(|| {
                        blaze_core::BlazeError::Command(
                            "Intervals.icu API key not configured. Run Blaze Settings to add it."
                                .into(),
                        )
                    })?;
                    let settings = store.get_settings()?;
                    let provider = IntervalsProvider::new(settings.intervals_athlete_id, key);
                    let today = Local::now().date_naive();
                    let rep = blaze_core::sync_engine::pull_intervals_activities(
                        &store, &provider, days, today,
                    )
                    .await?;
                    println!("{}", serde_json::to_string_pretty(&rep)?);
                }
            }
        }
        Commands::Intervals { sub } => match sub {
            IntervalsCmd::Inspect { days } => {
                let key = load_intervals_key().ok_or_else(|| {
                    blaze_core::BlazeError::Command(
                        "Intervals.icu API key not configured. Run Blaze Settings to add it."
                            .into(),
                    )
                })?;
                let store = ArchiveStore::open_default()?;
                let settings = store.get_settings()?;
                let provider = IntervalsProvider::new(settings.intervals_athlete_id, key);
                let today = Local::now().date_naive();
                let planned = blaze_core::sync_engine::preview_intervals_workouts(
                    &provider,
                    settings.prune_after_days,
                    settings.sync_days_ahead,
                    today,
                )
                .await?;
                let past = provider
                    .fetch_past_activities(today - chrono::Duration::days(days as i64), today)
                    .await?;
                println!(
                    "Planned workouts ({}d back / {}d ahead): {}",
                    settings.prune_after_days,
                    settings.sync_days_ahead,
                    planned.len()
                );
                for w in &planned {
                    println!(
                        "  {:<12} {:<28} {} steps",
                        w.date
                            .map(|d| d.to_string())
                            .unwrap_or_else(|| "unsched".into()),
                        w.name,
                        w.program.steps.len()
                    );
                }
                println!(
                    "\nCompleted activities (past {}d): {} available, {} Strava-restricted",
                    days,
                    past.activities.len(),
                    past.skipped_strava
                );
                for a in past.activities.iter().take(15) {
                    println!(
                        "  {:<22} {:<28} {:>6.2} km",
                        a.started_at.as_deref().unwrap_or("--"),
                        a.name,
                        a.distance_m / 1000.0
                    );
                }
            }
        },
        Commands::Apps { sub } => {
            let store = ArchiveStore::open_default()?;
            match sub {
                AppsCmd::List => {
                    let apps = list_watch_apps(&store)?;
                    if apps.is_empty() {
                        println!("No Blaze Companion Protocol apps archived yet.");
                    } else {
                        for a in apps {
                            println!(
                                "{:<18} {:<16} {:<10} {:>6} records  latest={}",
                                a.app_id,
                                a.name,
                                a.category,
                                a.total_records,
                                a.latest_day.as_deref().unwrap_or("--")
                            );
                        }
                    }
                }
                AppsCmd::Show { app_id, days } => {
                    let dash = get_app_dashboard(&store, &app_id, Some(days))?;
                    println!(
                        "{} ({}) — {} records, latest day: {}",
                        dash.summary.name,
                        dash.summary.app_id,
                        dash.summary.total_records,
                        dash.summary.latest_day.as_deref().unwrap_or("--")
                    );
                    for st in &dash.manifest.streams {
                        let total = dash.stream_counts.get(&st.id).copied().unwrap_or(0);
                        let shown = dash.streams.get(&st.id).map(|v| v.len()).unwrap_or(0);
                        println!(
                            "  stream {:<12} ({:?}): {} shown / {} total",
                            st.id, st.kind, shown, total
                        );
                    }
                }
                AppsCmd::Export {
                    app_id,
                    stream,
                    format,
                    out,
                    days,
                } => {
                    let dash = get_app_dashboard(&store, &app_id, days)?;
                    let records = dash.streams.get(&stream).ok_or_else(|| {
                        blaze_core::BlazeError::NotFound(format!(
                            "Stream '{stream}' not found for {app_id}"
                        ))
                    })?;
                    let body = match format.to_lowercase().as_str() {
                        "json" => export_stream_json(records)?,
                        "csv" => export_stream_csv(records, None),
                        other => {
                            return Err(blaze_core::BlazeError::Command(format!(
                                "Unsupported format '{other}' (use csv or json)"
                            )))
                        }
                    };
                    std::fs::write(&out, body)?;
                    println!("Exported {} records to {}", records.len(), out.display());
                }
            }
        }
        Commands::Smashrun { sub } => {
            let store = ArchiveStore::open_default()?;
            let secrets = SecretStore::open_default()?;
            match sub {
                SmashrunCmd::SetToken { token } => {
                    let tokens = SmashrunTokens::from_personal_token(token);
                    if tokens.access_token.is_empty() {
                        return Err(blaze_core::BlazeError::Command(
                            "Access token cannot be empty.".into(),
                        ));
                    }
                    secrets.set_smashrun_tokens(&tokens)?;
                    let acc = SmashrunProvider::new(tokens.access_token)
                        .test_connection()
                        .await?;
                    println!("Connected to Smashrun as {} ({}).", acc.name, acc.id);
                }
                SmashrunCmd::Auth {
                    client_id,
                    client_secret,
                } => {
                    let mut s = store.get_settings()?;
                    s.smashrun_client_id = client_id.clone();
                    store.save_settings(&s)?;
                    secrets.set_smashrun_client_secret(&client_secret)?;
                    let tokens =
                        run_browser_oauth_flow(&client_id, &client_secret, DEFAULT_REDIRECT_PORT)
                            .await?;
                    secrets.set_smashrun_tokens(&tokens)?;
                    let acc = SmashrunProvider::new(tokens.access_token)
                        .test_connection()
                        .await?;
                    println!("Connected to Smashrun as {} ({}).", acc.name, acc.id);
                }
                SmashrunCmd::Status => {
                    let Some(tokens) = secrets.get_smashrun_tokens() else {
                        println!("Smashrun not connected.");
                        return Ok(());
                    };
                    let acc = SmashrunProvider::new(tokens.access_token)
                        .test_connection()
                        .await?;
                    println!("Connected as {} ({})", acc.name, acc.id);
                }
                SmashrunCmd::Pull { days } => {
                    let mut tokens = secrets.get_smashrun_tokens().ok_or_else(|| {
                        blaze_core::BlazeError::Command(
                            "Smashrun not connected. Run `blaze smashrun auth` first.".into(),
                        )
                    })?;
                    if tokens.is_expired() {
                        if let (Some(rt), Some(secret)) = (
                            tokens.refresh_token.clone(),
                            secrets.get_smashrun_client_secret(),
                        ) {
                            let s = store.get_settings()?;
                            tokens = refresh_smashrun_tokens(&s.smashrun_client_id, &secret, &rt)
                                .await?;
                            let _ = secrets.set_smashrun_tokens(&tokens);
                        }
                    }
                    let provider = SmashrunProvider::new(tokens.access_token);
                    let rep = pull_smashrun_activities(
                        &store,
                        &provider,
                        days,
                        Local::now().date_naive(),
                    )
                    .await?;
                    println!("{}", serde_json::to_string_pretty(&rep)?);
                }
                SmashrunCmd::Upload { activity_id } => {
                    let tokens = secrets.get_smashrun_tokens().ok_or_else(|| {
                        blaze_core::BlazeError::Command("Smashrun not connected.".into())
                    })?;
                    let (summary, bytes) = store.load_activity_raw(&activity_id)?;
                    if !is_smashrun_supported_sport(&summary.sport) {
                        return Err(blaze_core::BlazeError::Command(format!(
                            "Smashrun only accepts running activities (this activity is '{}').",
                            summary.sport
                        )));
                    }
                    let provider = SmashrunProvider::new(tokens.access_token);
                    let res = provider
                        .upload_activity_fit(&bytes, &format!("{}.fit", summary.sha256))
                        .await?;
                    store.mark_uploaded(&summary.id, "smashrun", &res.remote_id)?;
                    println!(
                        "{}",
                        if res.already_existed {
                            "Already present on Smashrun.".to_string()
                        } else {
                            format!("Uploaded to Smashrun (ID {}).", res.remote_id)
                        }
                    );
                }
            }
        }
        Commands::Dev { sub } => match sub {
            DevCmd::Info => {
                let mut s = WatchSerial::open_default(Duration::from_secs(3))?;
                println!("{}", serde_json::to_string_pretty(&s.dev_info()?)?);
            }
            DevCmd::Apps => {
                let mut s = WatchSerial::open_default(Duration::from_secs(3))?;
                s.require_developer_mode()?;
                for a in s.dev_apps()? {
                    println!(
                        "{:<6} {:<10} {:<18} {:<20} {}",
                        a.pid, a.app_type, a.name, a.app_id, a.path
                    );
                }
            }
            DevCmd::Mem => {
                let mut s = WatchSerial::open_default(Duration::from_secs(3))?;
                s.require_developer_mode()?;
                println!("{}", serde_json::to_string_pretty(&s.dev_mem()?)?);
            }
            DevCmd::Launch { pid } => {
                let mut s = WatchSerial::open_default(Duration::from_secs(3))?;
                s.require_developer_mode()?;
                s.dev_launch(&pid)?;
                println!("Launched {pid}");
            }
            DevCmd::Stop { pid } => {
                let mut s = WatchSerial::open_default(Duration::from_secs(3))?;
                s.require_developer_mode()?;
                s.dev_stop(&pid)?;
                println!("Stopped {pid}");
            }
            DevCmd::Log { seconds } => {
                let mut s = WatchSerial::open_default(Duration::from_secs(3))?;
                s.require_developer_mode()?;
                s.dev_log(true)?;
                s.pump(Duration::from_secs(seconds), |chunk| {
                    print!("{}", String::from_utf8_lossy(chunk));
                })?;
                let _ = s.dev_log(false);
            }
            DevCmd::Install { uapp, drive } => {
                let res = install_uapp_to_drive(&uapp, drive.as_deref(), None)?;
                println!("{}", res.message);
            }
        },
    }
    Ok(())
}
