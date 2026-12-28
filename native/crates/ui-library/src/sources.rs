//! Sources: a streaming search across the provider routes, then a card per playback route
//! saying exactly what it can do — state, quality, capabilities, sign-in.

use std::rc::Rc;
use std::sync::Arc;

use cadence_protocol::{OriginKind, PlaybackEngine, QueueOrigin, RouteCapabilities, RouteId, RouteState, TrackRef, Tri, VisualsKind};
use cadence_ui::routes::{route_label, route_state_label};
use cadence_ui::services::SERVICES;
use cadence_ui::{Ui, format, tokens, tokens::font};
use cadence_widgets::{ButtonKind, Icon, add_glyph, button, icon, motion, route_badge, service_tile, toggle_chip};
use rune::{Anim, Color, Cursor, Cx, El, Shadow, Spring, Tx, col, el, row, text, text_input};

use crate::load::active_source_route;
use crate::state::Library;

fn sentence(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

// --- provider search ---------------------------------------------------------

/// One hit of the streaming search: art, title/artist, badge, time, a hover-revealed
/// play-next. Clicking the row plays the results from it.
fn hit_row(ui: &Ui, results: &Rc<Vec<Arc<TrackRef>>>, index: usize) -> El {
    let t = tokens();
    let Some(track) = results.get(index) else { return el() };
    let art_inner = match &track.artwork {
        Some(_) => cadence_widgets::art::artwork(ui, track.artwork.as_ref(), 38.0, 7.0),
        None => el().key("noart").w_full().h_full().radius(7.0).center().fill(t.well).child(icon(Icon::Note, 16.0, t.t4)),
    };
    let results = results.clone();
    let queued = ui.feature::<Library>().src.queued_next.as_ref() == Some(&track.id);
    row()
        .key(format!("hit-{}", track.id))
        .role("button")
        .label(format!("Play {}", track.title))
        .focusable(true)
        .cursor(Cursor::Pointer)
        .w_full()
        .center_y()
        .gap(12.0)
        .padding(6.0)
        .px(8.0)
        .radius(9.0)
        .hover_group()
        .hover_fill(Color::WHITE.alpha(0.05))
        .hover_motion(motion::ROW, motion::ROW)
        .press_fill(Color::WHITE.alpha(0.1))
        .press_motion(motion::ROW, motion::ROW)
        .focus_ring(2.0, 2.0, t.focus_ring)
        .child(el().key("art").size(38.0, 38.0).child(art_inner).a11y_hidden())
        .child(
            col()
                .key("tt")
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .child(text(track.title.clone()).font(font::body(550.0)).color(t.t1).truncate())
                .child(cadence_widgets::credits::artists(track, font::caption(400.0), t.t3)),
        )
        .child(route_badge(track.route))
        .child(text(format::time(track.duration_ms)).font(font::tabular(font::small(400.0))).color(t.t3).single_line())
        .child(
            el().key("next")
                .role("button")
                .label(format!("Play {} next", track.title))
                .focusable(true)
                .cursor(Cursor::Pointer)
                .size(30.0, 30.0)
                .radius(9.0)
                .center()
                .hover_group()
                .hover_fill(t.well_hi)
                .hover_motion(motion::CONTROL, motion::CONTROL)
                .press_scale(0.96)
                .press_motion(motion::PRESS, motion::PRESS)
                .focus_ring(2.0, 2.0, t.focus_ring)
                .group_opacity(0.0, 1.0)
                .group_motion(Anim::INSTANT, Anim::INSTANT)
                .help(if queued { "Plays next" } else { "Play next" })
                .child(add_glyph(ui, queued, 15.0, t.t3, ui.accent()))
                .on_press({
                    let track = track.clone();
                    move |ui: &mut Ui, tx: &mut Tx| {
                        ui.insert_next(std::slice::from_ref(&track));
                        ui.feature_mut::<Library>().src.queued_next = Some(track.id.clone());
                        ui.after(tx, ("source-queued-next", 0), 1.2, |ui, _| {
                            ui.feature_mut::<Library>().src.queued_next = None;
                            true
                        });
                    }
                }),
        )
        .on_press(move |ui: &mut Ui, _: &mut Tx| {
            let origin = QueueOrigin { kind: OriginKind::Provider, id: None, name: None };
            ui.play_tracks(&results, index, Some(origin));
        })
}

fn search_panel(ui: &Ui) -> El {
    let t = tokens();
    let st = ui.feature::<Library>();
    let capabilities = &ui.player.capabilities;
    let active = active_source_route(ui);
    let searchable: Vec<RouteId> = capabilities.iter().map(|c| c.route).filter(|r| *r != RouteId::Local).collect();

    let focused = st.src_search.focused;
    let field = row()
        .key("src-field")
        .grow(1.0)
        .shrink()
        .min_w(220.0)
        .max_w(460.0)
        .h(36.0)
        .px(12.0)
        .radius(18.0)
        .center_y()
        .gap(8.0)
        .fill(if focused { t.capsule_hi } else { t.capsule })
        .border(1.0, Color::WHITE.alpha(if focused { 0.16 } else { 0.07 }))
        .box_shadow(if focused {
            Shadow { spread: 3.0, color: ui.accent().alpha(0.22), ..Shadow::default() }
        } else {
            Shadow { y: 1.0, color: Color::WHITE.alpha(0.06), inset: true, ..Shadow::default() }
        })
        .motion(Spring::new(0.32, 0.0))
        .child(icon(Icon::Search, 16.0, Color::WHITE.alpha(0.55)))
        .child(
            text_input(&st.src_search, font::small(400.0))
                .key("src-search-input")
                .label("Search streaming catalog")
                .placeholder(format!("Search {}", route_label(active)), t.t3)
                .color(t.t1)
                .caret_color(t.t1)
                .grow(1.0)
                .shrink()
                .single_line()
                .on_edit(|ui: &mut Ui| &mut ui.feature_mut::<Library>().src_search)
                .on_input_key(|ui: &mut Ui, event, tx| {
                    // A plain search field keeps focus on Escape; the app's layers still get it.
                    if event.key == rune::Key::Escape {
                        ui.on_key(event, tx);
                        true
                    } else {
                        false
                    }
                }),
        );

    let mut bar = row().key("src-bar").w_full().center_y().gap(12.0).child(field);
    if searchable.len() > 1 {
        let mut pills = row().key("src-pills").gap(6.0).label("Streaming routes");
        for route in &searchable {
            let route = *route;
            pills = pills.child(toggle_chip(
                ui,
                format!("pill-{}", route.as_str()),
                route_label(route),
                route == active,
                move |ui: &mut Ui, _| {
                    ui.feature_mut::<Library>().src_route = Some(route);
                },
            ));
        }
        bar = bar.child(pills);
    }

    let mut panel = col().key("src-panel").w_full().pb(8.0).child(bar);

    let src = &st.src;
    if src.loading {
        panel = panel.child(text("Searching…").font(font::small(400.0)).color(t.t3).key("src-status").role("status").pt(18.0).pb(12.0));
    } else if let Some(error) = &src.error {
        let active_cap = ui.player.capabilities_of(active);
        let mut line = row()
            .key("src-err")
            .role("alert")
            .center_y()
            .gap(10.0)
            .pt(18.0)
            .pb(12.0)
            .child(text(error.clone()).font(font::small(400.0)).color(Color::srgb_u8(0xff, 0xb3, 0xa7)).wrap().shrink());
        if active_cap.is_some_and(|c| c.state == RouteState::Unauthenticated) {
            line = line.child(button(ButtonKind::Secondary, "src-error-signin", "Sign in", false, move |ui: &mut Ui, _: &mut Tx| {
                ui.sign_in(active)
            }));
        }
        panel = panel.child(line);
    } else if let Some(results) = &src.results {
        if results.is_empty() {
            panel = panel.child(text("No results.").font(font::small(400.0)).color(t.t3).key("src-status").pt(18.0).pb(12.0));
        } else {
            let mut hits = col().key("src-hits").w_full().gap(1.0).pt(6.0).pb(4.0);
            for index in 0..results.len() {
                hits = hits.child(hit_row(ui, results, index));
            }
            panel = panel.child(hits);
        }
    } else {
        panel = panel.child(
            text(format!("Results play through the {} route.", route_label(active)))
                .font(font::small(400.0))
                .color(t.t3)
                .key("src-status")
                .pt(18.0)
                .pb(12.0),
        );
    }
    panel
}

// --- route cards --------------------------------------------------------------

fn cap_chip(label: &'static str) -> El {
    let t = tokens();
    el().key(format!("chip-{label}"))
        .h(22.0)
        .px(8.0)
        .radius(6.0)
        .center()
        .fill(t.well_hi)
        .child(text(label).font(font::caption(550.0)).color(t.t2).single_line())
}

fn note_line(line: String) -> El {
    let t = tokens();
    row()
        .key("note")
        .w_full()
        .items_start()
        .gap(6.0)
        .child(text("•").font(font::caption(400.0)).color(t.t4).single_line())
        .child(text(line).font(font::caption(400.0)).color(t.t3).grow(1.0).wrap())
}

fn engine_label(engine: PlaybackEngine) -> &'static str {
    match engine {
        PlaybackEngine::NativePcm => "Native PCM",
        PlaybackEngine::ProviderEngine => "Provider engine",
        PlaybackEngine::None => "No engine",
    }
}

fn route_card(ui: &Ui, cap: &RouteCapabilities) -> El {
    let t = tokens();
    let (state_label, tone) = route_state_label(cap.state);
    let dot = match tone {
        cadence_ui::routes::StateTone::Ok => rune::oklch(0.78, 0.17, 150.0),
        cadence_ui::routes::StateTone::Warn => rune::oklch(0.8, 0.15, 75.0),
        cadence_ui::routes::StateTone::Dim => t.t4,
    };
    let head = row()
        .key("head")
        .w_full()
        .center_y()
        .gap(10.0)
        .children(SERVICES.iter().find(|service| service.platform == cap.route.provider()).map(|service| service_tile(service, 22.0)))
        .child(text(route_label(cap.route)).font(font::lead(650.0)).color(t.t1).truncate().shrink())
        .child(el().key("spacer").grow(1.0))
        .child(
            row().key("state").center_y().gap(6.0).pt(4.0).child(el().key("dot").size(6.0, 6.0).radius(3.0).fill(dot).a11y_hidden()).child(
                text(state_label)
                    .font(font::caption(550.0))
                    .color(if matches!(tone, cadence_ui::routes::StateTone::Ok) { t.t2 } else { t.t3 })
                    .single_line(),
            ),
        );
    let mut card = col().key("about").w_full().gap(10.0).child(head);

    if let Some(quality) = &cap.audio.quality_ceiling {
        card = card.child(text(sentence(quality)).font(font::small(550.0)).color(t.t2).key("quality").wrap().mt(-4.0));
    }
    if let Some(detail) = &cap.state_detail {
        let mut prose = font::small(400.0);
        prose.line_height = prose.size * 1.55;
        card = card.child(text(detail.clone()).font(prose).color(t.t3).key("detail").wrap());
    }

    let confirmed: Vec<&'static str> =
        [(cap.playback.gapless, "Gapless"), (cap.audio.eq, "EQ"), (cap.audio.pcm_access, "PCM"), (cap.audio.replay_gain, "ReplayGain")]
            .into_iter()
            .filter(|(tri, _)| *tri == Tri::Yes)
            .map(|(_, label)| label)
            .collect();
    if !confirmed.is_empty() {
        let mut chips = row().key("cap-chips").gap(5.0).mt(2.0).label("Capabilities");
        for label in confirmed {
            chips = chips.child(cap_chip(label));
        }
        card = card.child(chips);
    }

    let unconfirmed: Vec<&'static str> =
        [(cap.playback.gapless, "Gapless"), (cap.audio.eq, "EQ"), (cap.audio.pcm_access, "PCM"), (cap.audio.replay_gain, "ReplayGain")]
            .into_iter()
            .filter(|(tri, _)| *tri == Tri::Unknown)
            .map(|(_, label)| label)
            .collect();
    if !unconfirmed.is_empty() {
        card = card.child(
            text(format!("Not confirmed: {}", unconfirmed.join(", "))).font(font::caption(400.0)).color(t.t3).key("unconfirmed").wrap(),
        );
    }

    if cap.state == RouteState::Unauthenticated {
        let route = cap.route;
        // While the sign-in window is open a press brings it forward.
        let label = if cap.signing_in { "Waiting for sign-in…" } else { "Sign in" };
        card = card.child(
            button(ButtonKind::Primary(ui.paper()), format!("signin-{}", route.as_str()), label, false, move |ui: &mut Ui, _: &mut Tx| {
                ui.sign_in(route)
            })
            .self_start()
            .mt(4.0),
        );
    } else if cap.state == RouteState::Ready && cap.can_sign_out {
        let route = cap.route;
        card = card.child(
            button(ButtonKind::Secondary, format!("signout-{}", route.as_str()), "Sign out", false, move |ui: &mut Ui, _: &mut Tx| {
                ui.sign_out(route)
            })
            .self_start()
            .mt(4.0),
        );
    }

    // Details: the engine, the visuals source and the adapter's notes, behind a disclosure.
    let open = ui.feature::<Library>().src_details_open.contains(&cap.route);
    let route = cap.route;
    let summary = row()
        .key("details-summary")
        .role("button")
        .label(if open { "Hide details" } else { "Details" })
        .expanded(open)
        .focusable(true)
        .cursor(Cursor::Pointer)
        .self_start()
        .center_y()
        .hover_group()
        .hover_motion(Anim::INSTANT, Anim::INSTANT)
        .gap(3.0)
        .pt(5.0)
        .pb(3.0)
        .focus_ring(2.0, 2.0, t.focus_ring)
        .child(text("Details").font(font::caption(550.0)).color(t.t3).group_color(t.t1).single_line())
        .child(
            icon(Icon::ChevronDown, 12.0, t.t3)
                .group_color(t.t1)
                .rotate(if open { std::f32::consts::PI } else { 0.0 })
                .rotate_motion(rune::Curve::tween(0.16, rune::Easing::EASE_OUT)),
        )
        .on_press(move |ui: &mut Ui, _: &mut Tx| {
            let st = ui.feature_mut::<Library>();
            if !st.src_details_open.remove(&route) {
                st.src_details_open.insert(route);
            }
        });
    let mut details = col().key("details").w_full().gap(6.0).child(summary);
    if open {
        let visuals = if cap.visuals.kind == VisualsKind::PcmFft { "Spectrum visuals from the audio" } else { "Ambient visuals" };
        let mut notes = col().key("src-notes").gap(4.0).child(note_line(format!("{} · {}", engine_label(cap.playback.engine), visuals)));
        for note in &cap.notes {
            notes = notes.child(note_line(note.clone()));
        }
        details = details.child(notes);
    }
    // The cards of a row are as tall as the tallest; the disclosure stays at the bottom.
    col()
        .key(format!("route-{}", cap.route.as_str()))
        .pb(18.0)
        .gap(10.0)
        .justify_between()
        .child(col().w_full().gap(16.0).child(el().key("line").w_full().h(1.0).fill(t.hair)).child(card))
        .child(details)
}

/// Between two routes side by side.
const GUTTER: f32 = 32.0;

pub fn sources(ui: &Ui, cx: &mut Cx<Ui>) -> El {
    let st = ui.feature::<Library>();
    let window_w = cx.window_size().0;
    let t = tokens();

    // `.src` is its own scroller: it clears the top bar like the stage pages but keeps 32 px
    // sides at every width, and its bottom padding adds 60 to the player clearance.
    let mut content = col()
        .key("src-content")
        .w_full()
        .px(32.0)
        .pt(70.0)
        .pb(cadence_ui::metrics::PLAYER_CLEAR + 60.0)
        .gap(14.0)
        .child(
            row()
                .key("src-head")
                .w_full()
                .center_y()
                .gap(12.0)
                .child(text("Sources").role("heading").level(1).font(font::title_1(window_w, 700.0)).color(t.t1).single_line()),
        )
        .child(search_panel(ui))
        .child(text("Services").role("heading").level(2).font(font::title_3(700.0)).color(t.t1).key("src-h").mt(18.0).single_line());

    let capabilities = ui.player.capabilities.clone();
    if capabilities.is_empty() {
        content = content
            .child(text("No playback routes reported yet.").font(font::small(400.0)).color(t.t3).key("src-empty").role("status").py(30.0));
    } else {
        // The routes lay out as `repeat(auto-fill, minmax(280px, 1fr))`, each under a hairline.
        let stage_w = ui.stage_w(window_w);
        let width = stage_w - 64.0;
        let columns = ((width + GUTTER) / (280.0 + GUTTER)).floor().max(1.0) as usize;
        let card_w = (width - GUTTER * (columns - 1) as f32) / columns as f32;
        let rows = capabilities.len().div_ceil(columns);
        let mut grid = col().key("src-routes").w_full().gap(20.0);
        for line in 0..rows {
            let mut grid_row = row().key(format!("row-{line}")).w_full().gap(GUTTER).items_stretch();
            for column in 0..columns {
                if let Some(cap) = capabilities.get(line * columns + column) {
                    grid_row = grid_row.child(route_card(ui, cap).w(card_w));
                }
            }
            grid = grid.child(grid_row);
        }
        content = content.child(grid);
    }

    cadence_widgets::stage::page_scroll(ui, "src-scroll", &st.scroll, content)
}
