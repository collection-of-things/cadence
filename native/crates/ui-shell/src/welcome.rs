//! The short first listen. The final record is cut through to the actual, interactive window.
use cadence_protocol::{CatalogCollection, CatalogEntry, CatalogRequest, LibraryQuery, ProviderId, RouteId, ScanPhase, TrackRef};
use cadence_ui::{
    NAME, Ui, font,
    services::{Account, SERVICES},
    tokens,
};
use cadence_widgets::silk::{Silk, silk};
use cadence_widgets::{Icon, icon, motion, record, service_tile};
use rune::{Color, Cursor, El, FileDialogOptions, Key, LiveRegion, Tx, col, el, row, text};
use std::{cell::Cell, sync::Arc};

#[derive(Default, PartialEq, Copy, Clone)]
enum Step {
    #[default]
    Hello,
    Music,
    Light,
}

#[derive(Default)]
struct Welcome {
    step: Step,
    started: Option<f64>,
    age: f32,
    reduced: Cell<bool>,
    opening: Option<f64>,
    progress: f32,
    read: Option<u32>,
    local: Option<Arc<TrackRef>>,
    saved: Option<Arc<TrackRef>>,
    service: Option<ProviderId>,
}

impl Welcome {
    fn selection(&self) -> Option<&Arc<TrackRef>> {
        match self.service {
            Some(ProviderId::Local) => self.local.as_ref(),
            Some(_) => self.saved.as_ref(),
            None => None,
        }
    }
}

pub fn install(ui: &mut Ui) {
    ui.install(Welcome::default());
    ui.hooks.poll.push(poll);
    ui.hooks.key.insert(0, |ui, event, tx| {
        if !ui.welcome {
            return false;
        }
        if event.key == Key::Escape {
            finish(ui, tx, false);
        } else if event.key == Key::Enter && tx.focused().is_none() && ui.feature::<Welcome>().step == Step::Hello {
            step(ui, tx, Step::Music);
        } else {
            super::zoom::shortcut(ui, event, tx);
        }
        true
    });
}

fn poll(ui: &mut Ui, now: f64, tx: &mut Tx) -> bool {
    if !ui.welcome {
        let state = ui.feature_mut::<Welcome>();
        let Some(start) = state.opening else { return false };
        state.progress = ((now - start) / 0.44).clamp(0.0, 1.0) as f32;
        if state.progress >= 1.0 || !tx.window_visible() {
            *state = Welcome::default();
        } else {
            tx.wake_at(now + 1.0 / 120.0);
        }
        return true;
    }
    let revision = ui.player.scan_revision;
    let state = ui.feature_mut::<Welcome>();
    if state.opening.is_some() {
        *state = Welcome::default();
    }
    let start = *state.started.get_or_insert(now);
    let animate = state.age < 0.86 && state.step == Step::Hello;
    if animate {
        state.age = if state.reduced.get() || !tx.window_visible() { 1.0 } else { (now - start) as f32 };
        if state.age < 0.86 {
            tx.wake_at(now + 1.0 / 120.0);
        }
    }
    if state.read != Some(revision) {
        state.read = Some(revision);
        ui.run(ui.backend().library_tracks(LibraryQuery { limit: Some(1), ..Default::default() }), move |ui, tx, result| {
            if !ui.welcome || ui.feature::<Welcome>().read != Some(revision) {
                return;
            }
            match result {
                Ok(songs) => ui.feature_mut::<Welcome>().local = songs.into_iter().next(),
                Err(e) => ui.toast(tx, RouteId::Local, e.message, false),
            }
        });
    }
    let state = ui.feature::<Welcome>();
    if state.step == Step::Music
        && let Some(id) = state.service
        && cadence_ui::services::service(id).account(ui) == Account::SignedIn
    {
        step(ui, tx, Step::Light);
        return true;
    }
    animate
}

fn step(ui: &mut Ui, tx: &mut Tx, to: Step) {
    let state = ui.feature_mut::<Welcome>();
    state.step = to;
    if to != Step::Light {
        state.service = None;
        state.saved = None;
    } else if let Some(platform) = state.service
        && let Some(route) = cadence_ui::services::service(platform).route
    {
        // Keep the player available even when there are no saves or the service is offline.
        let request = CatalogRequest::Library { collection: CatalogCollection::Songs, offset: None, limit: Some(1) };
        ui.run(ui.backend().catalog(route, request), move |ui, tx, result| {
            if !ui.welcome || ui.feature::<Welcome>().service != Some(platform) {
                return;
            }
            match result {
                Ok(page) => {
                    ui.feature_mut::<Welcome>().saved = page
                        .sections
                        .into_iter()
                        .flat_map(|section| section.entries)
                        .find_map(|entry| if let CatalogEntry::Song { track } = entry { Some(track) } else { None })
                }
                Err(error) => ui.toast(tx, route, error.message, false),
            }
        });
    }
    if tx.focus_visible() {
        let focus = match to {
            Step::Hello => "welcome-start".to_owned(),
            Step::Music => "welcome-local".to_owned(),
            Step::Light => format!("room-{}", ui.room.name()),
        };
        tx.focus_when_shown(focus, true);
    }
    tx.animated();
}

fn finish(ui: &mut Ui, tx: &mut Tx, play: bool) {
    let state = std::mem::take(ui.feature_mut::<Welcome>());
    ui.welcome = false;
    if play {
        if let Some(platform) = state.service {
            ui.open_service(platform, tx);
        }
        if let Some(song) = state.selection() {
            ui.play_tracks(std::slice::from_ref(song), 0, None);
        }
        if !state.reduced.get() && ui.moves() && !tx.focus_visible() {
            *ui.feature_mut::<Welcome>() = Welcome { opening: Some(tx.clock()), ..state };
        }
    }
    tx.instant();
}

fn folder(_: &mut Ui, tx: &mut Tx) {
    tx.open_folder(FileDialogOptions { title: "Add music folder".into(), ..Default::default() }, |ui: &mut Ui, answer, tx| match answer {
        Ok(Some(path)) => ui.run(ui.backend().library_add_roots(vec![path]), |ui, tx, result| match result {
            Ok(()) if ui.welcome => {
                let state = ui.feature_mut::<Welcome>();
                state.read = None;
                state.service = Some(ProviderId::Local);
                step(ui, tx, Step::Light);
            }
            Ok(()) => {}
            Err(e) => ui.toast(tx, RouteId::Local, e.message, false),
        }),
        Ok(None) => {}
        Err(e) => ui.toast(tx, RouteId::Local, e.to_string(), false),
    });
}

fn control(key: &str, label: &str, action: impl Fn(&mut Ui, &mut Tx) + 'static) -> El {
    row()
        .key(key.to_owned())
        .role("button")
        .label(label.to_owned())
        .cursor(Cursor::Pointer)
        .focusable(true)
        .focus_ring(2.0, 3.0, tokens().focus_ring)
        .center()
        .gap(9.0)
        .px(18.0)
        .h(42.0)
        .radius(21.0)
        .fill(Color::BLACK.alpha(0.26))
        .hover_fill(Color::WHITE.alpha(0.13))
        .hover_motion(motion::CONTROL, motion::CONTROL)
        .press_scale(0.965)
        .press_motion(motion::PRESS, motion::PRESS)
        .on_press(action)
}

fn quiet(key: &str, label: &'static str, action: impl Fn(&mut Ui, &mut Tx) + 'static) -> El {
    control(key, label, action).child(text(label).font(font::small(600.0)).color(tokens().t1))
}

fn primary(ui: &Ui, key: &str, label: &str, action: impl Fn(&mut Ui, &mut Tx) + 'static) -> El {
    control(key, label, action)
        .h(48.0)
        .radius(24.0)
        .px(28.0)
        .fill(ui.room.light()[2])
        .hover_fill(Color::WHITE)
        .child(text(label.to_owned()).font(font::lead(680.0)).color(ui.room.stage()).single_line())
}

fn headline(title: &str, size: f32, color: Color) -> El {
    text(title.to_owned()).key("headline").role("heading").level(1).font(record::display(size)).color(color).single_line()
}

fn music(ui: &Ui, compact: bool) -> El {
    let mut choices = col().key("options").gap(9.0).center();
    let state = ui.feature::<Welcome>();
    if state.local.is_some() {
        choices = choices.child(
            primary(ui, "welcome-local", "Use my library", |ui, tx| {
                ui.feature_mut::<Welcome>().service = Some(ProviderId::Local);
                step(ui, tx, Step::Light)
            })
            .w(268.0),
        );
    }
    choices = choices.child(
        control(if state.local.is_some() { "welcome-folder" } else { "welcome-local" }, "Add a music folder", folder)
            .w(268.0)
            .h(49.0)
            .radius(14.0)
            .fill(tokens().well_hi)
            .justify_start()
            .child(service_tile(&SERVICES[2], 26.0))
            .child(text("Add a music folder").font(font::body(600.0)).color(tokens().t1)),
    );
    for svc in &SERVICES {
        let Some(route) = svc.route else { continue };
        let account = svc.account(ui);
        let label = match account {
            Account::SigningIn => "Waiting for sign-in…",
            _ => svc.name,
        };
        choices = choices.child(
            control(&format!("welcome-{}", svc.key), label, move |ui, tx| {
                ui.feature_mut::<Welcome>().service = Some(svc.platform);
                if svc.account(ui) == Account::SignedIn {
                    step(ui, tx, Step::Light);
                } else {
                    ui.sign_in(route);
                }
            })
            .w(268.0)
            .h(49.0)
            .radius(14.0)
            .fill(tokens().well_hi)
            .justify_start()
            .child(service_tile(svc, 26.0))
            .child(text(label).font(font::body(600.0)).color(tokens().t1))
            .children((account == Account::SignedIn).then(|| icon(Icon::Check, 15.0, tokens().t2))),
        );
    }
    col()
        .key("music")
        .center()
        .gap(if compact { 14.0 } else { 26.0 })
        .child(headline("Where’s your music?", if compact { 34.0 } else { 47.0 }, ui.room.light()[2]))
        .child(choices)
        .child(quiet("welcome-later", "Choose later", |ui, tx| {
            ui.feature_mut::<Welcome>().service = None;
            step(ui, tx, Step::Light);
        }))
}

fn room(ui: &Ui, compact: bool) -> El {
    let state = ui.feature::<Welcome>();
    let song = state.selection();
    let label = if song.is_some() { "Play song" } else { "Open player" };
    let mut action = primary(ui, "welcome-finish", label, |ui, tx| finish(ui, tx, true));
    if let Some(song) = song {
        action = action.label(format!("Play {} by {}", song.title, song.artist_line()));
    }
    let desc = if let Some(song) = song {
        format!("{}  ·  {}", song.title, song.artist_line())
    } else if state.service == Some(ProviderId::Local) && ui.player.scan.phase == ScanPhase::Scanning {
        "Looking for music…".into()
    } else if let Some(id) = state.service {
        cadence_ui::services::service(id).name.to_owned()
    } else {
        String::new()
    };
    col()
        .key("light")
        .center()
        .gap(if compact { 16.0 } else { 32.0 })
        .child(headline("Set the light.", if compact { 38.0 } else { 54.0 }, ui.room.light()[2]))
        .child(record::choices(ui, if compact { 140.0 } else { 176.0 }))
        .child(
            col()
                .center()
                .gap(10.0)
                .children((!desc.is_empty()).then(|| {
                    text(desc)
                        .role("status")
                        .live_region(LiveRegion::Polite)
                        .font(font::body(550.0))
                        .max_w(426.0)
                        .truncate()
                        .color(tokens().t1)
                }))
                .child(action),
        )
}

fn ease(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

/// The room's light over the whole window. It is drawn once and comes up as a picture.
fn field(ui: &Ui, w: f32, h: f32, up: f32) -> El {
    let ground = ui.room.stage();
    let cloth = silk("folds", [w, h], ui.room.light(), ground, Silk::window(w, h)).cache().opacity(up);
    el().key("light-field").absolute(0.0, 0.0).size(w, h).fill(ground).inert().a11y_hidden().child(cloth)
}

pub fn view(ui: &Ui, w: f32, h: f32, reduced: bool) -> El {
    let state = ui.feature::<Welcome>();
    state.reduced.set(reduced);
    let compact = h < 580.0 || w < 810.0;
    let age = if reduced { 1.0 } else { state.age };
    let intro = state.step == Step::Hello;
    let content = match state.step {
        Step::Hello => {
            let rise = ease((age - 0.14) / 0.42);
            let word = ease((age - 0.28) / 0.40);
            let width = if compact { 108.0 } else { 155.0 };
            let mut stack = record::stack(ui.room, width, ease(age / 0.4)).offset(0.0, if compact { 80.0 } else { 105.0 } * (1.0 - rise));
            stack = stack.opacity(ease(age / 0.15));
            col()
                .key("hello")
                .center()
                .gap(16.0)
                .child(stack)
                .child(headline(NAME, if compact { 56.0 } else { 76.0 }, ui.room.light()[2]).opacity(word).offset(0.0, 13.0 * (1.0 - word)))
                .child(
                    primary(ui, "welcome-start", "Get started", |ui, tx| step(ui, tx, Step::Music))
                        .mt(18.0)
                        .opacity(ease((age - 0.43) / 0.37)),
                )
        }
        Step::Music => music(ui, compact),
        Step::Light => room(ui, compact).offset(0.0, light_offset(compact)),
    };
    let mut root = el()
        .key("welcome")
        .size(w, h)
        .role("dialog")
        .label(format!("Welcome to {NAME}"))
        .center()
        .child(field(ui, w, h, if intro && ui.prefs.moving_background { ease((age - 0.1) / 0.69) } else { 1.0 }))
        .child(el().key("drag").absolute(0.0, 0.0).w_full().h(50.0).window_drag())
        .child(content.transition(rune::Transition::opacity()).transition_motion(motion::CONTROL, rune::Anim::INSTANT))
        .child(quiet("welcome-skip", "Skip", |ui, tx| finish(ui, tx, false)).pin(None, Some(14.0), Some(16.0), None));
    if state.step == Step::Light {
        root = root.child(opening_mark(ui, w, h, 0.0).0);
    }
    if !intro {
        root = root.child(
            quiet("welcome-back", "Back", |ui, tx| {
                let to = if ui.feature::<Welcome>().step == Step::Light { Step::Music } else { Step::Hello };
                ui.feature_mut::<Welcome>().age = 1.0;
                step(ui, tx, to);
            })
            .pin(None, Some(14.0), Some(100.0), None),
        );
    }
    root
}

fn light_offset(compact: bool) -> f32 {
    if compact { 23.0 } else { 40.0 }
}

/// A fixed anchor above the headline, independent of whether scanning has finished.
fn opening_mark(ui: &Ui, w: f32, h: f32, p: f32) -> (El, [f32; 2], f32) {
    let compact = h < 580.0 || w < 810.0;
    let travel = ease(p / 0.4);
    let start_r = if compact { 14.0 } else { 24.0 };
    let r = start_r + (52.0 - start_r) * travel;
    let spread = 1.0 - ease((p - 0.16) / 0.24);
    let x = w * 0.5;
    let y = h * 0.5 - (if compact { 142.0 } else { 193.0 }) * (1.0 - travel);
    let mark = record::stack(ui.room, 2.92 * r, spread).absolute(x - 1.46 * r, y - 1.27 * r);
    (mark, [x + 0.46 * r * spread, y - 0.27 * r * spread], r * 0.2)
}

pub fn reveal(ui: &Ui, root: El, w: f32, h: f32, reduced: bool) -> El {
    let state = ui.feature::<Welcome>();
    if state.opening.is_none() || reduced {
        return root;
    }
    let p = state.progress;
    let (mark, center, pin) = opening_mark(ui, w, h, p);
    let expansion = ((p - 0.31) / 0.69).clamp(0.0, 1.0);
    let hole = pin + 0.56 * w.hypot(h) * expansion.powf(1.65);
    let compact = h < 580.0 || w < 810.0;
    let mut curtain = el().key("opening").absolute(0.0, 0.0).size(w, h).inert().a11y_hidden().center().child(field(
        ui,
        w,
        h,
        if ui.prefs.moving_background { p } else { 0.0 },
    ));
    if p < 0.22 {
        curtain = curtain.child(room(ui, compact).offset(0.0, light_offset(compact)).opacity(1.0 - ease(p / 0.22)));
    }
    root.child(curtain.child(mark).cutout_circle(center, hole, hole + 1.0))
}
