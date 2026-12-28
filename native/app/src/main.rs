#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod backlight;
#[cfg(all(test, feature = "mock"))]
mod cost;
#[cfg(not(feature = "mock"))]
mod desktop;
#[cfg(all(test, feature = "mock"))]
mod kept_tests;
#[cfg(all(test, feature = "mock"))]
mod lyrics_parity;
mod pages;
#[cfg(all(test, feature = "mock"))]
mod pixel_tests;
mod scenes;
#[cfg(all(test, feature = "mock"))]
mod song_film;

use std::path::PathBuf;

#[cfg(target_os = "macos")]
use cadence_ui::zoom::Zoom;
use cadence_ui::{Ui, tokens};
use cadence_ui_shell::Slots;
use rune::{App, AppSpec, Titlebar};

#[cfg(not(feature = "mock"))]
fn main() -> std::process::ExitCode {
    desktop::run()
}

/// Canned data, nothing saved, and no tray or media keys.
#[cfg(feature = "mock")]
fn main() {
    rune::prewarm_gpu();
    app()
        .init(|| {
            // `CADENCE_MOCK_PROFILE=<folder>` starts from its cadence-ui.json, such as {"room":"grove"}.
            let storage = std::env::var_os("CADENCE_MOCK_PROFILE")
                .map_or_else(cadence_ui::Storage::in_memory, |dir| cadence_ui::Storage::in_dir(std::path::Path::new(&dir)));
            let mut ui = Ui::new(cadence_mock::MockBackend::from_env(), storage);
            install(&mut ui, std::env::temp_dir().join("cadence-mock-artwork"));
            ui
        })
        .run();
}

/// The window, without its state.
fn app() -> App<Ui> {
    let spec = AppSpec {
        min_size: Some((720.0, 480.0)),
        scenes: scenes::SCENES,
        fonts: tokens::FONTS,
        families: tokens::FAMILIES,
        setup: Some(Ui::setup),
        poll: Some(Ui::poll),
        on_key: Some(Ui::on_key),
        ..AppSpec::without_init(cadence_ui::NAME, (1280.0, 800.0), cadence_ui_shell::view)
    };
    let app = App::new(spec);
    // The Electron app asks for `-webkit-font-smoothing: antialiased`; other systems ignore it.
    #[cfg(target_os = "macos")]
    let app = app.font_smoothing(rune::FontSmoothing::Off);
    // Beside the standard menus. Elsewhere the window has no menu bar to put them in.
    #[cfg(target_os = "macos")]
    let app = [("Actual Size", "cmd+0", Zoom::Actual), ("Zoom In", "cmd+plus", Zoom::In), ("Zoom Out", "cmd+-", Zoom::Out)]
        .into_iter()
        .fold(app, |app, (title, keys, to)| {
            let item = rune::MenuItem::with_action(title, move |ui: &mut Ui, tx: &mut rune::Tx| ui.zoom_to(to, tx)).menu("View");
            app.menu_item(item.key_equivalent(keys.parse().expect("a written-out shortcut")))
        });
    #[cfg(target_os = "macos")]
    let app = app.menu_item(
        rune::MenuItem::with_action(format!("Welcome to {}", cadence_ui::NAME), |ui: &mut Ui, _: &mut rune::Tx| ui.show_welcome())
            .menu("Help"),
    );
    app.titlebar(Titlebar::new(tokens::metrics::TOPBAR_H).traffic_lights(10.0, 25.0))
        .compositor(cadence_ambient::AmbientCompositor::new())
        .prewarm_shaders([cadence_widgets::silk::shader()])
        .standard_menus()
        // As in a browser. By default macOS lets Tab reach only text fields.
        .tab_visits_controls(true)
        // Space is play/pause before the focused control ever sees it, going down and coming up.
        .on_key_capture(cadence_ui_shell::space_capture)
        .on_key_up_capture(cadence_ui_shell::space_capture_up)
        .on_rest(|ui, _| {
            cadence_widgets::art::rest(ui);
            false
        })
        .on_network_change(|ui, network, _| {
            if network.online {
                cadence_ui_catalog::retry_failed(ui);
                cadence_ui_shell::retry_playlists(ui);
            }
        })
}

/// The moving colours: behind the pages the open page's light, behind Now Playing its liquid.
fn colours(ui: &Ui, cx: &mut rune::Cx<Ui>) -> rune::El {
    cadence_ambient::light(ui, backlight::look(ui, cx));
    cadence_ambient::field(ui, cx)
}

/// Every crate's state and hooks. Order matters only for keys: the first to use one wins.
fn install(ui: &mut Ui, artwork_cache: PathBuf) {
    cadence_widgets::art::install(ui, artwork_cache);
    cadence_ambient::install(ui);
    cadence_ui_catalog::install(ui);
    cadence_ui_library::install(ui);
    cadence_ui_lyrics::install(ui);
    cadence_ui_player::install(ui);
    cadence_ui_settings::install(ui);
    cadence_ui_shell::install(
        ui,
        Slots {
            page: pages::page,
            title: pages::title,
            search: cadence_ui_catalog::search,
            player_bar: cadence_ui_player::player_bar,
            lyrics_panel: cadence_ui_lyrics::lyrics_panel,
            queue_panel: cadence_ui_player::queue_panel,
            now_playing: cadence_ui_lyrics::now_playing,
            ambient: colours,
        },
    );
}
