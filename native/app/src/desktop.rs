//! Cadence as a desktop app: one instance per profile, the tray, media keys, sleep, and quitting.
//! The window itself is `main.rs`.

use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use cadence_backend::{BackendOptions, CadenceBackend};
use cadence_protocol::{PlaybackCommand, PlaybackSnapshot, PlaybackStatus};
use cadence_system::{Acquire, MediaArtwork, MediaCommand, MediaInfo, MediaSession, SuspendAction, SuspendPolicy};
use cadence_ui::{Listener, Storage, Ui};
use rune::{AppHandle, MessageDialog, PowerEvent, QuitCleanup, QuitReason, Tray, TrayError, TrayEvent, TrayIcon, TrayItem, TraySpec, Tx};

/// Longer than the backend's own deadline, so it normally finishes by itself.
const QUIT_DEADLINE: Duration = Duration::from_secs(3);

pub fn run() -> ExitCode {
    if log::set_logger(&StderrLog).is_ok() {
        log::set_max_level(log::LevelFilter::Info);
    }
    let profile = cadence_system::data_dir();
    let app = crate::app();
    // Also available in a signed release where the inspector is deliberately absent.
    let app = if silent() && std::env::var_os("CADENCE_USER_DATA").is_some() && std::env::var_os("CADENCE_BACKGROUND").is_some() {
        app.open_inactive()
    } else {
        app
    };
    let handle = app.handle();

    let activate = handle.clone();
    let _instance = match cadence_system::acquire_instance(&profile, move || activate.open()) {
        Ok(Acquire::Acquired(guard)) => guard,
        Ok(Acquire::AlreadyRunning) => return ExitCode::SUCCESS,
        Ok(Acquire::ElectronRunning { .. }) => {
            return refuse("This library is already open", "Quit the other player, then open this one again.");
        }
        Err(e) => return refuse("Could not open the data folder", &format!("{}\n{e}", profile.display())),
    };
    rune::prewarm_gpu();
    // Detect an existing library before opening the backend creates its files.
    let first_run = !["cadence-settings.json", "cadence-ui.json", "library.db"].iter().any(|name| profile.join(name).exists());
    let (backend, storage) = match open(&profile) {
        Ok(opened) => opened,
        Err(e) => return refuse("Could not open the library", &e.message),
    };

    let quit = handle.clone();
    backend.on_terminate(move || quit.quit());
    let late = backend.clone();
    app.init(move || {
        let mut ui = Ui::new(backend, storage);
        crate::install(&mut ui, profile.join("artwork"));
        cadence_ambient::prepare_beats(&mut ui, &profile);
        let log = |name| std::env::var_os(name).map(Into::into);
        ui.install(Desktop { rhythm_log: log("CADENCE_RHYTHM"), sync_log: log("CADENCE_SYNC"), ..Desktop::default() });
        ui.welcome = first_run;
        ui.hooks.poll.push(|ui, _, _| {
            follow_playback(ui);
            write_rhythm(ui);
            write_sync(ui);
            false
        });
        ui
    })
    .on_ready(move |_| {
        late.start();
        let tray = handle.clone();
        handle.update_if(move |ui, _| {
            ui.feature_mut::<Desktop>().tray = tray_icon(tray).map_err(|e| log::warn!("no tray icon: {e}")).ok();
            // A silent run leaves the media keys to whatever can be heard.
            if !silent() {
                let keys = ui.handle();
                ui.feature_mut::<Desktop>().media = MediaSession::new(move |key| keys.update(move |ui, tx| on_media_key(ui, tx, key)));
            }
            follow_playback(ui);
            false
        });
    })
    .on_power(on_power)
    .on_quit(|ui, _| {
        ui.storage().flush();
        ui.cache.flush();
        // The system does not wait for `on_quit_cleanup` when the session ends.
        if rune::quit_reason() == Some(QuitReason::SessionEnd) {
            ui.backend().shutdown();
        }
    })
    .on_quit_cleanup(QUIT_DEADLINE, |ui, cleanup: QuitCleanup, _| {
        let backend = ui.backend().clone();
        std::thread::spawn(move || {
            backend.shutdown();
            cleanup.finish();
        });
    })
    .run();
    ExitCode::SUCCESS
}

fn open(profile: &Path) -> cadence_protocol::Result<(Arc<CadenceBackend>, Storage)> {
    cadence_import::run_once(profile);
    let mut options = BackendOptions::for_profile(profile.to_path_buf(), env!("CARGO_PKG_VERSION"));
    options.audio.null_sink = silent();
    options.audio.null_staged = silent();
    Ok((CadenceBackend::open(options)?, Storage::in_dir(profile)))
}

/// How the liquid follows a song, for checks and for songs that it follows badly. With
/// `CADENCE_RHYTHM` a file gets a line of numbers whenever it has moved and when a tempo is found or
/// lost, on the clock of the audio. `ahead` is how long before it is heard the newest sound was known.
/// Nothing in it names a song or an account.
fn write_rhythm(ui: &mut Ui) {
    use std::io::Write;
    let Some(path) = ui.feature::<Desktop>().rhythm_log.clone() else { return };
    let rhythm = cadence_ambient::rhythm(ui);
    let desktop = ui.feature_mut::<Desktop>();
    let seen = (rhythm.flown, rhythm.tempo.is_some());
    if std::mem::replace(&mut desktop.rhythm_seen, seen) == seen {
        return;
    }
    let now = cadence_protocol::now_ms();
    let song = ui.player.clock.position_at(rhythm.beat_ms);
    let tempo = rhythm.tempo.unwrap_or(0.0);
    let line = format!(
        r#"{{"pushes":{},"now":{now:.1},"beat":{:.1},"song":{song:.1},"tempo":{tempo:.1},"pace":{:.2},"strength":{:.2},"surge":{:.3},"flown":{:.4},"ahead":{:.0}}}"#,
        rhythm.pushes,
        rhythm.beat_ms,
        rhythm.pace,
        rhythm.strength,
        rhythm.surge,
        rhythm.flown,
        rhythm.newest_ms - now
    );
    let written = std::fs::OpenOptions::new().create(true).append(true).open(path).and_then(|mut file| writeln!(file, "{line}"));
    if let Err(error) = written {
        log::warn!("no rhythm log: {error}");
    }
}

/// Where the lyrics are and what is heard, for checks. With `CADENCE_SYNC` a file gets a line of numbers each time the
/// window looks at the player; `heard` has the moment each new spectrum frame is heard and its peak, in which a
/// made-up song can say its own place.
fn write_sync(ui: &mut Ui) {
    use std::io::Write;
    let Some(path) = ui.feature::<Desktop>().sync_log.clone() else { return };
    ui.listen(Listener::Check, true);
    let mut heard = Vec::new();
    while let Some(frame) = ui.next_frame(Listener::Check, |_| true) {
        heard.push(format!("[{:.1},{:.5}]", frame.at_ms, frame.peak));
    }
    let clock = ui.player.clock;
    let line = format!(
        r#"{{"now":{:.1},"clock":{:.1},"lyrics":{:.1},"status":"{:?}","heard":[{}]}}"#,
        cadence_protocol::now_ms(),
        clock.now(),
        cadence_ui_lyrics::parity_position(ui, false).unwrap_or(-1.0),
        ui.player.snapshot.status,
        heard.join(",")
    );
    let written = std::fs::OpenOptions::new().create(true).append(true).open(path).and_then(|mut file| writeln!(file, "{line}"));
    if let Err(error) = written {
        log::warn!("no sync log: {error}");
    }
}

/// `CADENCE_SILENT=1` plays to no device: for checks on a computer someone is using.
fn silent() -> bool {
    std::env::var_os("CADENCE_SILENT").is_some_and(|value| value == "1")
}

/// Say why the app does not start.
fn refuse(message: &str, detail: &str) -> ExitCode {
    eprintln!("{message}: {detail}");
    MessageDialog::error(message).title(cadence_ui::NAME).detail(detail).show();
    ExitCode::FAILURE
}

/// What the app keeps beside the window's own state.
#[derive(Default)]
struct Desktop {
    /// The icon leaves the menu bar with this.
    tray: Option<Tray>,
    media: Option<MediaSession>,
    sleep: SuspendPolicy,
    /// What Now Playing was last told.
    shown: Option<(Option<Arc<str>>, PlaybackStatus, f64, f64)>,
    /// This computer's own playback, also while a phone plays.
    local_status: Option<PlaybackStatus>,
    /// How far the liquid was and whether there was a tempo when that was written down last.
    rhythm_seen: (f64, bool),
    rhythm_log: Option<std::path::PathBuf>,
    sync_log: Option<std::path::PathBuf>,
}

fn follow_playback(ui: &mut Ui) {
    let snapshot = &ui.player.snapshot;
    let shown = Some((snapshot.current.as_ref().map(|c| c.queue_id.clone()), snapshot.status, snapshot.duration_ms, snapshot.position_ms));
    let local_status = Some(ui.player.local_snapshot.status);
    let desktop = ui.feature::<Desktop>();
    if desktop.shown == shown && desktop.local_status == local_status {
        return;
    }
    let info = media_info(snapshot, ui.player.clock.now());
    let desktop = ui.feature_mut::<Desktop>();
    if let Some(media) = &mut desktop.media {
        desktop.shown = shown;
        media.update(info.as_ref());
    }
    if desktop.local_status != local_status {
        desktop.local_status = local_status;
        local_status.into_iter().for_each(|status| desktop.sleep.on_status_change(status));
    }
}

fn media_info(snapshot: &PlaybackSnapshot, position_ms: f64) -> Option<MediaInfo> {
    let track = &snapshot.current.as_ref()?.track;
    Some(MediaInfo {
        title: track.title.clone(),
        artist: track.artist_line(),
        album: track.album.clone(),
        artwork: track.artwork.as_ref().and_then(|art| MediaArtwork::from_cover_url(&art.url)),
        duration_ms: snapshot.duration_ms,
        position_ms,
        status: snapshot.status,
    })
}

fn on_media_key(ui: &mut Ui, tx: &mut Tx, command: MediaCommand) {
    match command {
        MediaCommand::Toggle => ui.toggle_play(tx, false),
        MediaCommand::Play if !ui.player.shows_pause() => ui.toggle_play(tx, false),
        MediaCommand::Pause if ui.player.shows_pause() => ui.toggle_play(tx, false),
        MediaCommand::Play | MediaCommand::Pause => {}
        MediaCommand::Next => ui.next(),
        MediaCommand::Previous => ui.previous(),
        MediaCommand::Stop => ui.send(PlaybackCommand::Stop),
        MediaCommand::SeekBy(ms) => ui.seek_by(ms),
        MediaCommand::SetPosition(ms) => ui.seek(ms),
    }
}

/// Pause for sleep, so nothing sounds over a closed lid, and carry on only when that was why it paused.
fn on_power(ui: &mut Ui, event: PowerEvent, _: &mut Tx) {
    let status = ui.player.local_snapshot.status;
    let sleep = &mut ui.feature_mut::<Desktop>().sleep;
    let action = match event {
        PowerEvent::WillSleep => sleep.on_suspend(status),
        PowerEvent::DidWake { user: true } => sleep.on_resume(),
        _ => SuspendAction::Nothing,
    };
    match action {
        SuspendAction::Pause => ui.send(PlaybackCommand::Pause),
        SuspendAction::Resume => ui.send(PlaybackCommand::Resume),
        SuspendAction::Nothing => {}
    }
}

fn tray_icon(app: AppHandle<Ui>) -> Result<Tray, TrayError> {
    let item = |id: &str, label: &str| TrayItem::Action { id: id.into(), label: label.into(), enabled: true };
    let spec = TraySpec::new("cadence", cadence_ui::NAME, tray_image()?)
        .tooltip(cadence_ui::NAME)
        .menu(vec![item("show", &format!("Show {}", cadence_ui::NAME)), TrayItem::Separator, item("quit", "Quit")])
        // A menu bar item opens its menu; a tray icon brings the window back.
        .menu_on_primary_click(cfg!(target_os = "macos"));
    Tray::new(spec, move |event| match event {
        TrayEvent::Activate { token: Some(token) } => app.activate(token),
        TrayEvent::Activate { token: None } => app.open(),
        TrayEvent::Menu(id) if id == "quit" => app.quit(),
        TrayEvent::Menu(_) => app.open(),
        _ => {}
    })
}

#[cfg(target_os = "macos")]
fn tray_image() -> Result<TrayIcon, TrayError> {
    let standard = TrayIcon::from_png(include_bytes!("../icons/trayTemplate.png"))?;
    let retina = TrayIcon::from_png(include_bytes!("../icons/trayTemplate@2x.png"))?;
    Ok(standard.with_representation(retina).template(true))
}

#[cfg(not(target_os = "macos"))]
fn tray_image() -> Result<TrayIcon, TrayError> {
    TrayIcon::from_png_resized(include_bytes!("../icons/icon.png"), 32)
}

struct StderrLog;

impl log::Log for StderrLog {
    fn enabled(&self, line: &log::Metadata) -> bool {
        line.level() <= log::Level::Warn || line.target().starts_with("cadence")
    }

    fn log(&self, line: &log::Record) {
        if self.enabled(line.metadata()) {
            eprintln!("[{}] {}", line.target(), line.args());
        }
    }

    fn flush(&self) {}
}
