//! The Settings page: a section list on the left, the chosen section's controls on the right.

mod audio;
mod layout;
mod library;
mod phone;
mod sections;
mod state;
#[cfg(test)]
mod tests;

use cadence_ui::tokens::{font, metrics};
use cadence_ui::{Location, SettingsSection, Ui, tokens};
use cadence_widgets::{motion, page_title_row, stage::page_mask};
use rune::{Current, Cursor, Cx, El, ScrollSpec, Tx, col, el, row, text};

/// Below this stage width the section list is a row of pills above the card.
const NARROW_STAGE_W: f32 = 820.0;
/// The page's own padding above its title.
const PAGE_TOP: f32 = metrics::TOPBAR_H + 14.0;

const SECTIONS: [(SettingsSection, &str); 7] = [
    (SettingsSection::Accounts, "Accounts"),
    (SettingsSection::Library, "Library"),
    (SettingsSection::Audio, "Audio engine"),
    (SettingsSection::Player, "Player"),
    (SettingsSection::Appearance, "Appearance"),
    (SettingsSection::Phone, "Phone"),
    (SettingsSection::About, "About"),
];

pub fn install(ui: &mut Ui) {
    ui.install(state::Settings::default());
    ui.hooks.navigated.push(state::navigated);
    ui.hooks.poll.push(state::poll);
    ui.hooks.key.push(state::arrow_key);
}

/// `Location::Settings`.
pub fn settings(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    let Location::Settings(section) = *ui.nav.location() else { return el() };
    let window_w = cx.window_size().0;
    let narrow = ui.stage_w(window_w) <= NARROW_STAGE_W;
    let body = match section {
        SettingsSection::Accounts => sections::accounts(ui),
        SettingsSection::Library => library::library(ui),
        SettingsSection::Audio => audio::audio(ui),
        SettingsSection::Player => sections::player(ui),
        SettingsSection::Appearance => sections::appearance(ui),
        SettingsSection::Phone => phone::phone(ui, window_w),
        SettingsSection::About => sections::about(),
    };
    let body = body.key("set-body").max_w(640.0);
    let layout = if narrow {
        col().gap(16.0).child(sections_nav(section, true, window_w <= 900.0)).child(body.w_full())
    } else {
        row().items_start().gap(28.0).child(sections_nav(section, false, window_w <= 900.0)).child(body.grow(1.0).min_w(0.0))
    };
    let scroll = ui.feature::<state::Settings>().scroll.clone();
    let page = col()
        .key("settings-scroll")
        .gap(14.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .on_scroll_offset(cadence_widgets::stage::watch_scroll(&scroll, "settings-scroll".into()))
        .px(32.0)
        .pt(PAGE_TOP)
        .child(page_title_row(window_w, "Settings", None))
        // Space of the page itself would not count as something to scroll to, and the player would lie
        // over the last row.
        .child(layout.key("set-layout").w_full().pb(metrics::PLAYER_CLEAR + 60.0));
    page_mask(page).key("settings-page")
}

fn sections_nav(current: SettingsSection, pills: bool, compact_rows: bool) -> El {
    let nav = if pills { row().w_full().flex_wrap() } else { col().w(190.0).sticky_top(PAGE_TOP) };
    nav.key("set-nav")
        .role("navigation")
        .label("Settings sections")
        .gap(2.0)
        .children(SECTIONS.iter().map(|&(section, label)| nav_row(section, label, section == current, pills, compact_rows)))
}

fn nav_row(section: SettingsSection, label: &'static str, active: bool, pill: bool, compact_rows: bool) -> El {
    let t = tokens();
    let compact = pill && compact_rows;
    let mut item = row()
        .key(format!("set-nav-{label}"))
        .role("button")
        .label(label)
        .focusable(true)
        .cursor(Cursor::Pointer)
        .center_y()
        .h(if compact { 40.0 } else { 36.0 })
        .pl(14.0)
        .pr(if pill { 14.0 } else { 10.0 })
        .radius(10.0)
        .hover_group()
        .hover_motion(motion::CONTROL, motion::CONTROL)
        .press_scale(0.985)
        .press_motion(motion::PRESS, motion::PRESS)
        .focus_ring(2.0, 2.0, t.focus_ring)
        .on_press(move |ui: &mut Ui, tx: &mut Tx| ui.navigate(Location::Settings(section), tx));
    if !pill {
        item = item.w_full();
    }
    if compact {
        item = item.justify_center();
    }
    let weight = if active { 650.0 } else { 550.0 };
    let mut name = text(label).key("label").font(font::small(weight)).color(if active { t.t1 } else { t.t2 }).single_line();
    if active {
        item = cadence_widgets::light::chosen(item).current(Current::Page);
    } else {
        item = item.hover_fill(t.well);
        name = name.group_color(t.t1);
    }
    item.child(name)
}
