//! Shared Cadence controls, artwork loading, and the motion rules they use.
//!
//! Every public widget is a plain function or small builder returning a Rune [`El`]. Their state
//! type is always [`cadence_ui::Ui`]; per-control state that the app does not own lives in the
//! feature installed by [`art::install`].

pub mod art;
pub mod buttons;
pub mod card_choice;
pub mod card_look;
pub mod cards;
pub mod credits;
pub mod edges;
pub mod hero;
pub mod icons;
pub mod inputs;
pub mod light;
pub mod menu;
pub mod motion;
pub mod page;
pub mod player_choice;
pub mod record;
pub mod service;
pub mod shelf;
pub mod sidebar_choice;
pub mod silk;
pub mod sleeve;
pub mod slider;
pub mod stage;
pub mod state;
pub mod track_row;

pub use buttons::{ButtonKind, ControlRing, button, icon_button, play_button, play_pill, round_action, round_button};
pub use cards::{CardActions, Lead, lead_card, round_card, square_card};
pub use edges::edge_shadows;
pub use hero::{Hero, HeroPicture, hero_page};
pub use icons::{Icon, add_glyph, icon, speaker_icon};
pub use inputs::{Segment, segmented, select_button, switch, text_field};
pub use menu::{MenuItem, MenuSpec, close_menu, context_menu, menu_button, open_menu};
pub use page::{
    empty_state, error_state, home_title_row, page_title_row, quiet_route_badge, route_badge, section_heading, service_state, skeleton,
    toggle_chip, toolbar,
};
pub use service::{EYEBROW_TOP, service_eyebrow, service_tile};
pub use shelf::Shelf;
pub use sleeve::{Behind, Sleeve, sleeve_page};
pub use slider::{DragSlider, SliderKind, SliderStep, SliderVisuals, Stretch, rubber_band, value_from_x};
pub use track_row::{TrackRow, TrackRowVariant, level_bar, now_bars, rise, track_menu_items};

/// Install the shared widget state and overlay hook once. [`art::install`] calls this for you;
/// apps that install artwork must not call both.
pub fn install(ui: &mut cadence_ui::Ui) {
    ui.install(state::WidgetsState::new());
    ui.hooks.overlays.push(menu::overlay);
    ui.hooks.navigated.push(|ui, _| ui.feature_mut::<state::WidgetsState>().lookup += 1);
    ui.hooks.track_changed.push(|ui, tx| {
        // An explicit row press can hand its cover to the next snapshot. Automatic
        // advances, media keys and skip have no source and never start a flight.
        ui.feature_mut::<state::WidgetsState>().landing = None;
        if let Some((id, index)) = ui.feature_mut::<state::WidgetsState>().play_source.take()
            && ui.player.track().is_some_and(|track| track.id == id)
            && ui.moves()
        {
            ui.feature_mut::<state::WidgetsState>().landing = Some(format!("song-{index}-{id}"));
            tx.animated();
            tx.unclipped_flights();
        }
    });
}
