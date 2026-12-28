//! The top-bar search field and its instant-results panel.

use cadence_glass::Glass;
use cadence_protocol::CatalogEntry;
use cadence_ui::{LibraryTab, Location, Ui, tokens, tokens::font};
use rune::shape::{LineCap, Shape};
use rune::{
    Anim, Beat, Color, Cursor, Curve, Cx, Easing, El, InputMode, Key, KeyEvent, LoopSpec, PointerEvent, Sequence, Spring, Transition, Tx,
    el, row, text_input,
};

use crate::actions;
use crate::search::{PanelRow, panel_rows, results_for, selected_index};
use crate::search_panel::{self, kbd};
use cadence_widgets::motion;

fn close_panel(ui: &mut Ui, tx: &mut Tx) {
    ui.feature_mut::<crate::Catalog>().dismissed = true;
    tx.blur();
}

fn result_entries(results: &crate::state::SearchResults) -> Vec<CatalogEntry> {
    results.all.iter().map(|hit| hit.item.entry.clone()).collect()
}

pub fn take_row(ui: &mut Ui, tx: &mut Tx, row: &PanelRow, results: &crate::state::SearchResults, play: bool) {
    match row {
        PanelRow::All => {
            let query = results.query.clone();
            close_panel(ui, tx);
            if !query.is_empty() {
                ui.navigate(Location::search(query), tx);
            }
        }
        PanelRow::Item { item } => {
            let entry = item.entry.clone();
            close_panel(ui, tx);
            if play {
                actions::play_entry(ui, entry);
            } else {
                actions::open_entry(ui, tx, entry, result_entries(results));
            }
        }
    }
}

fn move_active(rows: &[PanelRow], down: bool, ui: &mut Ui, tx: &mut Tx) {
    if rows.is_empty() {
        return;
    }
    let st = ui.feature_mut::<crate::Catalog>();
    let current = selected_index(rows, st.active_key.as_deref()).unwrap_or(0);
    let next = if down { (current + 1) % rows.len() } else { (current + rows.len() - 1) % rows.len() };
    st.active_key = Some(rows[next].key());
    tx.scroll_into_view_in(search_panel::LIST, search_panel::row_key(&rows[next]));
}

fn streaming_key(ui: &mut Ui, event: &KeyEvent, tx: &mut Tx, on_page: bool) -> bool {
    let (text, dismissed, results, rows) = {
        let st = ui.feature::<crate::Catalog>();
        let route = actions::search_route(ui);
        let results = results_for(ui, route, &st.search_edit.text);
        let rows = panel_rows(&results, &st.recents, route);
        (st.search_edit.text.clone(), st.dismissed, results, rows)
    };
    match event.key {
        Key::Escape => {
            if !on_page && !dismissed && !text.is_empty() {
                ui.feature_mut::<crate::Catalog>().dismissed = true;
            } else {
                ui.feature_mut::<crate::Catalog>().search_edit.replace_text("");
                tx.blur();
            }
            true
        }
        Key::Down | Key::Up | Key::Left | Key::Right => {
            if dismissed {
                let st = ui.feature_mut::<crate::Catalog>();
                st.dismissed = false;
                st.active_key = None;
                return true;
            }
            if on_page || rows.is_empty() {
                return false;
            }
            let next = matches!(event.key, Key::Down) || (text.is_empty() && matches!(event.key, Key::Right));
            let prev = matches!(event.key, Key::Up) || (text.is_empty() && matches!(event.key, Key::Left));
            if !next && !prev {
                return false;
            }
            move_active(&rows, next, ui, tx);
            true
        }
        Key::Enter => {
            let query = text.trim().to_owned();
            let command = if cfg!(target_os = "macos") { event.mods.cmd } else { event.mods.ctrl };
            let shift = event.mods.shift;
            if on_page {
                if !results.settled {
                    return true;
                }
                let Some(hit) = results.top.clone() else { return true };
                if command {
                    actions::play_entry(ui, hit.item.entry.clone());
                } else {
                    actions::open_entry(ui, tx, hit.item.entry.clone(), result_entries(&results));
                }
                return true;
            }
            if dismissed {
                let st = ui.feature_mut::<crate::Catalog>();
                st.dismissed = false;
                st.active_key = None;
                return true;
            }
            if !query.is_empty() && (rows.is_empty() && !results.settled || shift) {
                let row = PanelRow::All;
                take_row(ui, tx, &row, &results, command);
                return true;
            }
            if rows.is_empty() {
                return true;
            }
            let st = ui.feature::<crate::Catalog>();
            let index = selected_index(&rows, st.active_key.as_deref()).unwrap_or(0);
            let row = rows[index].clone();
            take_row(ui, tx, &row, &results, command);
            true
        }
        _ => false,
    }
}

fn local_key(ui: &mut Ui, event: &KeyEvent, tx: &mut Tx) -> bool {
    match event.key {
        Key::Escape => {
            ui.feature_mut::<crate::Catalog>().local_edit.replace_text("");
            tx.blur();
            true
        }
        Key::Enter => {
            let query = ui.feature::<crate::Catalog>().local_edit.text.trim().to_owned();
            ui.feature_mut::<crate::Catalog>().local_edit.replace_text("");
            tx.blur();
            ui.navigate(Location::Library { tab: LibraryTab::Songs, query: (!query.is_empty()).then_some(query), nonce: 0 }, tx);
            true
        }
        _ => false,
    }
}

fn clear_button(streaming: bool) -> El {
    let t = tokens();
    el().key("catalog-search-clear")
        .role("button")
        .label("Clear search")
        .cursor(Cursor::Pointer)
        .size(20.0, 20.0)
        .radius(10.0)
        .fill(Color::WHITE.alpha(0.16))
        .hover_fill(Color::WHITE.alpha(0.26))
        .hover_motion(motion::CONTROL, motion::CONTROL)
        .press_scale(0.9)
        .press_motion(motion::PRESS, motion::PRESS)
        .focus_ring(2.0, 2.0, t.focus_ring)
        .center()
        .preserve_focus_on_press(true)
        .child(cadence_widgets::icon(cadence_widgets::Icon::Close, 10.0, t.t1))
        .on_press(move |ui: &mut Ui, tx: &mut Tx| {
            let st = ui.feature_mut::<crate::Catalog>();
            st.dismissed = false;
            if streaming {
                st.search_edit.replace_text("");
            } else {
                st.local_edit.replace_text("");
            }
            tx.focus_when_shown("catalog-search-input", false);
        })
}

/// `.topbar-search`: a share of the stage, never reaching the history and window controls.
fn field_width(ui: &Ui, ww: f32, open: bool) -> f32 {
    let stage = ui.stage_w(ww);
    let guard = 134.0 + ui.lights_pad(ww);
    let width = if open {
        (stage * 0.62).min(580.0)
    } else if ww <= 900.0 {
        (stage * 0.46).min(320.0)
    } else {
        (stage * 0.44).min(460.0)
    };
    width.min(stage - 2.0 * guard).max(120.0).round()
}

/// The width left for a title between the history buttons and the centred field.
pub(crate) fn title_room(ui: &Ui, cx: &Cx<Ui>) -> f32 {
    let ww = cx.window_size().0;
    let buttons = ui.lights_pad(ww) + 122.0 + 10.0;
    (ui.stage_w(ww) - field_width(ui, ww, false)) / 2.0 - buttons - 8.0
}

/// `.search-spin`: a ring with one lit quarter, shown once the wait is long enough to notice.
pub(crate) fn wait_ring(ui: &Ui) -> El {
    const TURN: &[Beat] = &[Beat::new(0.0).rotate(0.0), Beat::new(0.7).rotate(std::f32::consts::TAU).easing(Easing::LINEAR)];
    // A 13 px box with a 1.5 px border; its top border is the quarter from -45 to 45 degrees.
    let ring = Shape::new()
        .stroke_svg("M6.5 0.75A5.75 5.75 0 1 1 6.5 12.25A5.75 5.75 0 1 1 6.5 0.75Z", 1.5, LineCap::Butt, Color::WHITE.alpha(0.16))
        .stroke_svg("M2.434 2.434A5.75 5.75 0 0 1 10.566 2.434", 1.5, LineCap::Butt, Color::WHITE.alpha(0.67));
    let mut turning = el().key("catalog-search-ring").size(13.0, 13.0).shape(ring);
    if ui.moves() {
        turning = turning.looping(LoopSpec::sequence(Sequence::new(TURN).repeating()));
    }
    el().key("catalog-search-wait")
        .size(13.0, 13.0)
        .enter_delay(0.18)
        .transition(Transition::opacity())
        .inert()
        .a11y_hidden()
        .child(turning)
}

/// The search field in the top bar, with the panel that hangs from it.
pub fn search(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    let t = tokens();
    let streaming_route = actions::search_route(ui);
    let streaming = streaming_route.is_some();
    let st = ui.feature::<crate::Catalog>();
    let edit = if streaming { &st.search_edit } else { &st.local_edit };
    let focused = edit.focused;
    let on_search_page = matches!(ui.nav.location(), Location::Search { .. });
    let open = streaming && focused && !st.dismissed && !on_search_page;
    let ww = cx.window_size().0;
    let narrow = ww <= 900.0;
    let width = field_width(ui, ww, open);
    let results = results_for(ui, streaming_route, &st.search_edit.text);
    let loading = streaming
        && !results.query.is_empty()
        && streaming_route.is_some_and(|route| st.instant.get(&route).is_some_and(|instant| instant.inflight.contains(&results.query)));

    let input = text_input(edit, font::small(400.0))
        .key("catalog-search-input")
        .label(ui.service().search)
        .placeholder(ui.service().search, t.t2)
        .color(t.t1)
        .caret_color(t.t1)
        .w(width)
        .h(36.0)
        .pl(36.0)
        .pr(64.0)
        .single_line()
        .align_y(rune::Align::Center)
        .input_mode(InputMode::Search)
        .on_edit(move |ui| {
            let streaming = actions::search_route(ui).is_some();
            let st = ui.feature_mut::<crate::Catalog>();
            if streaming { &mut st.search_edit } else { &mut st.local_edit }
        })
        .on_input_change(move |ui, _tx| {
            if actions::search_route(ui).is_some() {
                let query = {
                    let st = ui.feature_mut::<crate::Catalog>();
                    st.dismissed = false;
                    st.search_edit.text.clone()
                };
                if matches!(ui.nav.location(), Location::Search { .. }) {
                    ui.nav.edit_search(&query);
                }
            }
        })
        .on_input_key(move |ui, event, tx| {
            if actions::search_route(ui).is_some() {
                streaming_key(ui, event, tx, matches!(ui.nav.location(), Location::Search { .. }))
            } else {
                local_key(ui, event, tx)
            }
        });

    let shell = Glass::THIN.on(el().key("catalog-search-shell").radius(18.0), "search-field").w(width).h(36.0);
    let mut shell = if focused { shell.fill(t.glass_hover).border(1.5, ui.accent().alpha(0.75)) } else { shell }
        .motion(if ui.moves() { motion::SPRING_UI } else { Spring::NONE })
        .child(cadence_widgets::icon(cadence_widgets::Icon::Search, 16.0, Color::WHITE.alpha(0.6)).absolute(13.0, 10.0).inert())
        .child(input.absolute(0.0, 0.0));
    if focused && st.dismissed {
        // The field already has the focus, so a click in it has to bring the panel back itself.
        shell = shell.on_any_press(|ui: &mut Ui, _, at: PointerEvent, _: &mut Tx| {
            if (0.0..=at.w).contains(&at.x) && (0.0..=at.h).contains(&at.y) {
                ui.feature_mut::<crate::Catalog>().dismissed = false;
            }
        });
    }

    if !edit.text.is_empty() {
        shell = shell.child(clear_button(streaming).absolute(width - 29.0, 8.0));
    } else if !narrow {
        shell = shell.child(
            row()
                .key("catalog-search-keys")
                .pin(None, Some(0.0), Some(12.0), Some(0.0))
                .center_y()
                .gap(3.0)
                .inert()
                .opacity(if focused { 0.0 } else { 1.0 })
                .opacity_motion(Anim::new(Curve::tween(0.12, Easing::EASE)))
                .child(kbd(if cfg!(target_os = "macos") { "⌘" } else { "Ctrl" }))
                .child(kbd("K")),
        );
    }
    if loading {
        shell = shell.child(wait_ring(ui).absolute(width - 49.0, 11.5));
    }

    let mut out = el().key("catalog-search").w(width).h(36.0).child(shell);
    if open {
        let left = (width - width.max(362.0)) / 2.0;
        out = out.child(search_panel::panel(ui, width, cx.window_size().1, &results).absolute(left, 44.0));
    }
    out
}
