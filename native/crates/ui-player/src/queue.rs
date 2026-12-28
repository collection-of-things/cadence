//! Up Next: a virtualised queue list with jump, removal and reordering.

use std::borrow::Cow;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use cadence_protocol::{PlaybackCommand, PlaybackStatus, QueueItem};
use cadence_ui::{Ui, color::mix as oklab_mix, tokens, tokens::font};
use rune::{Beat, Color, Cursor, DragPayload, El, GrowthSpec, KeyEvent, ScrollSpec, Tx, col, el, row, text};

use cadence_widgets::{ControlRing, Icon, art::artwork, icon, level_bar, motion, quiet_route_badge, rise};

use crate::format::{artists_line, format_time};
use crate::state::{feature, feature_mut};

#[derive(Clone, Debug)]
struct QueueDrag(Arc<str>);

fn queue_row_height() -> f32 {
    64.0
}

fn owner_label(ui: &Ui) -> &'static str {
    if ui.player.queue.owner == cadence_protocol::QueueOwner::Provider {
        "Playing from the provider queue"
    } else if ui.player.queue.shuffle {
        "Shuffled"
    } else {
        "Play order"
    }
}

fn move_item(ui: &mut Ui, queue_id: &Arc<str>, delta: isize) {
    let Some(from) = ui.player.queue.items.iter().position(|item| &item.queue_id == queue_id) else { return };
    let to = from.saturating_add_signed(delta).min(ui.player.queue.items.len().saturating_sub(1));
    if from != to {
        ui.send(PlaybackCommand::Move { from_index: from, to_index: to });
    }
}

fn drop_move(ui: &mut Ui, source: &Arc<str>, target: &Arc<str>) {
    if source == target {
        return;
    }
    let queue = &ui.player.queue;
    let Some(from) = queue.items.iter().position(|item| &item.queue_id == source) else { return };
    let Some(to) = queue.items.iter().position(|item| &item.queue_id == target) else { return };
    ui.send(PlaybackCommand::Move { from_index: from, to_index: to });
}

fn small_action(
    key: String,
    label: &'static str,
    help: &'static str,
    which: Icon,
    disabled: bool,
    action: impl Fn(&mut Ui, &mut Tx) + 'static,
) -> El {
    let t = tokens();
    el().key(key)
        .role("button")
        .label(label)
        .help(help)
        .focusable(!disabled)
        .disabled(disabled)
        .cursor(if disabled { Cursor::Default } else { Cursor::Pointer })
        .size(28.0, 28.0)
        .radius(8.0)
        .center()
        .opacity(if disabled { 0.35 } else { 1.0 })
        .hover_group()
        .hover_fill(t.well_hi)
        .hover_motion(motion::CONTROL, motion::CONTROL)
        .press_scale(0.96)
        .press_motion(motion::PRESS, motion::PRESS)
        .control_ring(!disabled, 2.0, 1.0, t.focus_ring)
        .child(icon(which, 15.0, t.t2).group_color(t.t1))
        .on_press(action)
}

fn eq_bars(ui: &Ui, large: bool, playing: bool, row_h: f32) -> El {
    const HEIGHT: f32 = 15.0;
    const PLAYING: [&[Beat]; 3] = [&rise(0.82, HEIGHT), &rise(0.56, HEIGHT), &rise(0.70, HEIGHT)];
    // CSS starts each bar part-way through its first cycle; this is the rest of that cycle.
    const DELAYS: [f64; 3] = [0.0, 0.88, 0.98];
    let size = if large { 56.0 } else { 44.0 };
    let mut bars = row()
        .key("eq")
        .absolute(if large { 12.0 } else { 8.0 }, (row_h - size) / 2.0)
        .size(size, size)
        .radius(if large { 12.0 } else { 9.0 })
        .justify_center()
        .items_end()
        .pb(if large { 12.0 } else { 9.0 })
        .fill(Color::BLACK.alpha(0.48))
        .paint_order(1)
        .gap(2.0)
        .a11y_hidden();
    for index in 0..3 {
        let motion = (playing && ui.moves()).then_some((PLAYING[index], DELAYS[index]));
        let still = if playing { [0.55, 1.0, 0.75] } else { [0.35, 0.75, 0.5] }[index];
        bars = bars.child(level_bar(format!("eq-bar-{index}"), [2.5, HEIGHT], 1.0, ui.accent(), still, motion));
    }
    bars
}

fn heading_style(mut style: rune::TextStyle) -> rune::TextStyle {
    style.line_height = style.size * 1.2;
    style
}

fn queue_row(ui: &Ui, display_index: usize, item: &QueueItem, large: bool) -> El {
    let t = tokens();
    let queue = &ui.player.queue;
    let current = ui.player.snapshot.current.as_ref().is_some_and(|current| current.queue_id == item.queue_id);
    let playing = current && ui.player.snapshot.status == PlaybackStatus::Playing;
    let shuffle = queue.shuffle;
    let count = queue.items.len();
    let index = queue.items.iter().position(|candidate| candidate.queue_id == item.queue_id).unwrap_or(0);
    let queue_id = item.queue_id.clone();
    let track = item.track.clone();
    let row_h = if large { 72.0 } else { 56.0 };
    let art_size = if large { 56.0 } else { 44.0 };
    let radius = if large { 16.0 } else { 14.0 };
    let odd = display_index % 2 == 1;
    let show_route = large && feature(ui).queue_show_routes;
    let drop = feature(ui).drop_target.as_ref() == Some(&item.queue_id);
    // YouTube Music leaves the length out of the songs on its shelves.
    let length = if track.duration_ms > 0.0 { format_time(track.duration_ms) } else { String::new() };
    let label = [track.title.as_str(), &artists_line(&track.artists), &length]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(", ");

    let up_id = queue_id.clone();
    let down_id = queue_id.clone();
    let remove_id = queue_id.clone();
    let jump_id = queue_id.clone();
    let enter_id = queue_id.clone();
    let wrap_id = queue_id.clone();
    let drag_id = queue_id.clone();
    let target_id = queue_id.clone();
    let hover_target = queue_id.clone();

    let action_buttons = row()
        .key("action-buttons")
        .pin(None, Some((row_h - 32.0) / 2.0), Some(8.0), None)
        .center_y()
        .gap(2.0)
        .padding(2.0)
        .radius(10.0)
        .fill(rune::oklcha(0.15, 0.005, 285.0, 0.9))
        .border(1.0, t.hair_soft)
        .shadow(4.0, 14.0, Color::BLACK.alpha(0.32))
        .group_opacity(0.0, 1.0)
        .scale_xy(if ui.moves() { 0.96 } else { 1.0 }, if ui.moves() { 0.96 } else { 1.0 })
        .group_scale(if ui.moves() { 1.0 / 0.96 } else { 1.0 })
        .group_motion(rune::Curve::tween(0.14, rune::Easing::EASE_OUT), rune::Curve::tween(0.12, rune::Easing::EASE_OUT))
        .child(small_action(
            format!("q-up-{queue_id}"),
            "Move up",
            if shuffle { "Reorder unavailable while shuffled" } else { "Move up" },
            Icon::Up,
            shuffle || index == 0,
            move |ui, _| move_item(ui, &up_id, -1),
        ))
        .child(small_action(
            format!("q-down-{queue_id}"),
            "Move down",
            if shuffle { "Reorder unavailable while shuffled" } else { "Move down" },
            Icon::Down,
            shuffle || index + 1 >= count,
            move |ui, _| move_item(ui, &down_id, 1),
        ))
        .child(small_action(format!("q-remove-{queue_id}"), "Remove from queue", "Remove from queue", Icon::Close, false, move |ui, _| {
            ui.send(PlaybackCommand::Remove { queue_ids: vec![remove_id.clone()] })
        }));
    // Now Playing sets the second line over the moving colours, where it needs more light.
    let quiet = match (current, large) {
        (true, _) => t.t2,
        (false, true) => Color::WHITE.alpha(0.72),
        (false, false) => t.t3,
    };
    let duration_font = font::tabular(if large { font::body(400.0) } else { font::small(400.0) });
    let duration = || {
        let mut duration_text = text(length).key("duration").font(duration_font).color(quiet).single_line();
        if large {
            duration_text = duration_text.text_shadow(0.0, 1.0, 14.0, Color::BLACK.alpha(0.45));
        }
        row().key("duration-box").w(if large { 35.0 } else { 32.5 }).center_y().justify_end().child(duration_text)
    };
    let meta = if show_route {
        row().key("tail").center_y().gap(14.0).group_opacity(1.0, 0.0).child(quiet_route_badge(track.route)).child(duration())
    } else {
        row().key("tail").center_y().gap(8.0).group_opacity(1.0, 0.0).child(duration())
    };

    let mut body = row()
        .key(format!("q-row-{queue_id}"))
        .role("button")
        .label(label)
        .focusable(true)
        .cursor(Cursor::Pointer)
        .w_full()
        .h(row_h)
        .px(if large { 12.0 } else { 8.0 })
        .radius(radius)
        .center_y()
        .gap(if large { 14.0 } else { 8.0 })
        // Over the colours of Now Playing a row needs a ground of its own. On black it does not.
        .fill(Color::WHITE.alpha(match (large, current, odd) {
            (true, true, _) => 0.10,
            (true, false, true) => 0.028,
            _ => 0.0,
        }))
        .hover_fill(if large && current { Color::WHITE.alpha(0.14) } else { t.well })
        .hover_motion(motion::ROW, motion::ROW)
        .press_fill(Color::WHITE.alpha(0.1))
        .focus_ring(2.0, -2.0, ui.accent().alpha(0.7))
        .hover_group()
        .child(artwork(ui, track.artwork.as_ref(), art_size, if large { 12.0 } else { 9.0 }))
        .child(
            col()
                .grow(1.0)
                .shrink()
                .items_start()
                .gap(2.0)
                .child({
                    let mut title_el = text(track.title.clone())
                        .font(if large { heading_style(font::title_3(650.0)) } else { heading_style(font::body(650.0)) })
                        .color(if current { oklab_mix(Color::WHITE, ui.accent(), 0.45) } else { t.t1 })
                        .truncate();
                    if large {
                        title_el = title_el.text_shadow(0.0, 1.0, 14.0, Color::BLACK.alpha(0.45));
                    }
                    title_el
                })
                .child({
                    let face = if large { heading_style(font::body(400.0)) } else { heading_style(font::small(400.0)) };
                    let mut artist_el = cadence_widgets::credits::artists(&track, face, quiet);
                    if large {
                        artist_el = artist_el.text_shadow(0.0, 1.0, 14.0, Color::BLACK.alpha(0.45));
                    }
                    artist_el
                }),
        )
        .child(meta)
        .child(action_buttons)
        .on_press(move |ui: &mut Ui, _: &mut Tx| ui.play_queue_id(jump_id.clone()))
        .on_key(move |ui: &mut Ui, ev: &KeyEvent, _: &mut Tx| {
            if matches!(ev.key, rune::Key::Enter) {
                ui.play_queue_id(enter_id.clone());
                true
            } else {
                false
            }
        });
    if current {
        body = body.current(rune::Current::Location).child(eq_bars(ui, large, playing, row_h));
    }
    if drop {
        body = body
            .child(el().key("drop-line").pin(Some(12.0), Some(-4.0), Some(12.0), None).h(2.0).radius(1.0).fill(ui.accent()).a11y_hidden());
    }
    if !shuffle {
        body = body
            .on_drag_payload(move |_: &Ui| Some(DragPayload::tagged("cadence/queue-row", QueueDrag(drag_id.clone()))))
            .drag_preview_label(track.title.clone())
            .accepts_payload(|ui: &Ui, payload| !ui.player.queue.shuffle && payload.is::<QueueDrag>())
            .on_payload_hover(move |ui: &mut Ui, hover, _tx| {
                let state = feature_mut(ui);
                if hover.over() {
                    state.drop_target = Some(hover_target.clone());
                } else if hover.left() && state.drop_target.as_ref() == Some(&hover_target) {
                    state.drop_target = None;
                }
            })
            .on_payload_drop_as(move |ui: &mut Ui, payload: &QueueDrag, _, _| {
                feature_mut(ui).drop_target = None;
                drop_move(ui, &payload.0, &target_id);
            })
            .on_payload_drag_end(|ui: &mut Ui, _, _| {
                feature_mut(ui).drop_target = None;
            });
    }
    col().key(format!("q-wrap-{wrap_id}")).w_full().px(8.0).py(4.0).child(body)
}

fn empty() -> El {
    let t = tokens();
    col()
        .key("queue-empty")
        .w_full()
        .grow(1.0)
        .center()
        .px(24.0)
        .py(40.0)
        .gap(5.0)
        .child(el().key("empty-icon").size(44.0, 44.0).radius(14.0).center().fill(t.well).mb(5.0).child(icon(Icon::Note, 22.0, t.t4)))
        .child(text("Queue is empty").font(font::body(650.0)).color(t.t1).single_line())
        .child(text("Music you play will show up here.").font(font::small(400.0)).color(t.t3).wrap().max_w(210.0))
}

/// Up Next, filling the side panel under its tabs.
pub fn queue_panel(ui: &Ui, large: bool) -> El {
    let t = tokens();
    let state = feature(ui);
    let count = state.queue_order.len();
    let row_height = if large { 80.0 } else { queue_row_height() };
    let small_print = |weight| if large { font::small(weight) } else { font::caption(weight) };
    let header = row()
        .key("queue-owner")
        .w_full()
        .px(18.0)
        .pt(2.0)
        .pb(10.0)
        .center_y()
        .justify_between()
        .gap(12.0)
        .child(text(owner_label(ui)).font(small_print(550.0)).color(if large { t.t2 } else { t.t4 }).truncate().grow(1.0).shrink())
        .child(
            el().key("queue-count")
                .min_w(24.0)
                .h(if large { 24.0 } else { 22.0 })
                .px(7.0)
                .radius(12.0)
                .center()
                .fill(t.well)
                .border(1.0, t.hair_soft)
                .child(
                    text(if count == 1 { "1 song".into() } else { format!("{count} songs") })
                        .font(font::tabular(small_print(650.0)))
                        .color(t.t2)
                        .single_line(),
                ),
        );

    if count == 0 {
        return col().key("queue-panel").w_full().h_full().label("Queue").child(header).child(empty()).on_escape(
            |ui: &mut Ui, tx: &mut Tx| {
                crate::close_queue_with_focus(ui, tx);
            },
        );
    }

    let revision = state.queue_revision;
    let rows = col()
        .key("queue-rows")
        .w_full()
        .growth(GrowthSpec::default())
        .virtual_rows(
            count + 1,
            row_height,
            move |ui: &Ui, row| {
                if row == count {
                    return Cow::Owned("queue-end".to_string());
                }
                let state = feature(ui);
                state
                    .queue_order
                    .get(row)
                    .and_then(|index| ui.player.queue.items.get(*index))
                    .map_or_else(|| Cow::Owned(format!("missing-{row}")), |item| Cow::Borrowed(item.queue_id.as_ref()))
            },
            move |ui: &Ui, row| {
                if row == count {
                    return el().key("queue-end").h(28.0).a11y_hidden();
                }
                feature(ui).rows_built.fetch_add(1, Ordering::Relaxed);
                let state = feature(ui);
                let Some(index) = state.queue_order.get(row).copied() else { return el() };
                let Some(item) = ui.player.queue.items.get(index) else { return el() };
                queue_row(ui, row, item, large)
            },
        )
        .virtual_row_heights(move |_: &Ui, row| if row == count { 28.0 } else { row_height })
        .virtual_rows_version(revision);

    let current_key = ui.player.queue.current().map(|item| item.queue_id.to_string());
    let scroll_mem = feature(ui).queue_scroll.clone();
    let scroll = col()
        .key("queue-scroll")
        .w_full()
        .grow(1.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .on_scroll_offset(cadence_widgets::stage::watch_scroll(&scroll_mem, "queue-scroll".into()))
        .scroll_edge_fade(28.0)
        .child(rows)
        .on_mount(move |_ui: &mut Ui, tx: &mut Tx| {
            if let Some(key) = current_key.clone() {
                tx.scroll_center_in("queue-scroll", key);
            }
        });

    col().key("queue-panel").w_full().h_full().role("complementary").label("Queue").child(header).child(scroll)
}
