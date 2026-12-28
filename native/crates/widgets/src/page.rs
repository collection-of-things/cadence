//! Page-level pieces: headings, placeholders, errors, badges, chips and toolbars.

use cadence_protocol::RouteId;
use cadence_ui::{Ui, routes::route_label, tokens, tokens::font};
use rune::{Color, Cursor, El, Tx, col, el, row, text};

use crate::{ButtonKind, Icon, button, icon, motion};

/// The page title row (`page-head`): large responsive title at the leading side and arbitrary
/// trailing actions. `window_w` drives the same clamp as the CSS type scale.
pub fn page_title_row(window_w: f32, title: impl Into<std::rc::Rc<str>>, trailing: Option<El>) -> El {
    let mut row_el = row()
        .key("page-head")
        .w_full()
        .center_y()
        .justify_between()
        .gap(16.0)
        .mb(22.0)
        .child(text(title.into()).role("heading").level(1).font(font::title_1(window_w, 700.0)).color(tokens().t1).wrap());
    if let Some(trailing) = trailing {
        row_el = row_el.child(trailing);
    }
    row_el
}

/// The title of a service's home page, with the service named beside it. One line, so that the large
/// first card stands high in the window.
pub fn home_title_row(ui: &cadence_ui::Ui, window_w: f32, title: impl Into<std::rc::Rc<str>>, trailing: Option<El>) -> El {
    row()
        .key("home-head")
        .w_full()
        .center_y()
        .justify_between()
        .mb(14.0)
        .child(
            row()
                .center_y()
                .gap(14.0)
                .child(text(title.into()).role("heading").level(1).font(font::title_1(window_w, 700.0)).color(tokens().t1).single_line())
                .child(crate::service_eyebrow(ui.service()).mb(0.0)),
        )
        .children(trailing)
}

/// A 17 pt section heading.
pub fn section_heading(title: impl Into<std::rc::Rc<str>>) -> El {
    text(title.into()).role("heading").level(2).font(font::title_3(700.0)).color(tokens().t1).truncate()
}

/// Centred empty state with the 60×60 rounded icon well. Returns the outer state; append an
/// action button as a child when the page has one.
pub fn empty_state(key: impl Into<String>, glyph: Icon, title: impl Into<std::rc::Rc<str>>, body: impl Into<std::rc::Rc<str>>) -> El {
    let mark = el().key("icon").size(60.0, 60.0).radius(18.0).center().fill(tokens().well).child(icon(glyph, 26.0, tokens().t3));
    state(key, mark, title, body)
}

/// [`empty_state`] about a music service, under its own mark.
pub fn service_state(
    key: impl Into<String>,
    service: &cadence_ui::services::Service,
    title: impl Into<std::rc::Rc<str>>,
    body: impl Into<std::rc::Rc<str>>,
) -> El {
    let hue = service.color();
    let mark = el()
        .size(100.0, 84.0)
        .center()
        .a11y_hidden()
        .child(el().absolute(0.0, 6.0).size(72.0, 72.0).radius(36.0).fill(hue.alpha(0.16)))
        .child(el().absolute(14.0, 3.0).size(72.0, 72.0).radius(36.0).fill(hue.alpha(0.32)))
        .child(crate::service_tile(service, 72.0).absolute(28.0, 0.0));
    state(key, mark, title, body)
}

fn state(key: impl Into<String>, mark: El, title: impl Into<std::rc::Rc<str>>, body: impl Into<std::rc::Rc<str>>) -> El {
    let t = tokens();
    col()
        .key(key.into())
        .w_full()
        .center()
        .padding(24.0)
        .py(96.0)
        .gap(6.0)
        .child(mark)
        .child(text(title.into()).role("heading").level(2).font(crate::record::display(23.0)).color(t.t1).mt(12.0).wrap())
        .child(text(body.into()).font(font::body(400.0)).color(t.t2).wrap().max_w(520.0))
}

/// Error copy with the React app's quiet retry button.
pub fn error_state(key: impl Into<String>, message: impl Into<std::rc::Rc<str>>, retry: impl Fn(&mut Ui, &mut Tx) + 'static) -> El {
    empty_state(key, Icon::Refresh, "Something went wrong", message.into())
        .child(button(ButtonKind::Secondary, "retry", "Try again", false, retry).mt(14.0))
}

/// A quiet rectangular loading placeholder. No shimmer: Cadence skeletons are static.
pub fn skeleton(key: impl Into<String>, width: f32, height: f32, radius_px: f32) -> El {
    el().key(key.into()).size(width, height).radius(radius_px).fill(Color::WHITE.alpha(0.06)).a11y_hidden()
}

/// Small route badge. Colour follows the service, matching `rb-*` in `styles.css`.
pub fn route_badge(route: RouteId) -> El {
    let (ink, fill) = match route {
        RouteId::Local => ([168, 198, 255], Color::srgb_u8(88, 130, 255).alpha(0.16)),
        RouteId::SpotifyLibrespot | RouteId::SpotifyWeb => ([75, 227, 130], Color::srgb_u8(30, 215, 96).alpha(0.14)),
        RouteId::AppleMusickit => ([255, 125, 148], Color::srgb_u8(250, 45, 72).alpha(0.15)),
        RouteId::YoutubeMusic => ([255, 138, 128], Color::srgb_u8(255, 78, 69).alpha(0.15)),
    };
    badge(route, cadence_ui::color::color(ink), fill)
}

/// The same badge in the player bar and the queue, where the service's colour would be noise.
pub fn quiet_route_badge(route: RouteId) -> El {
    badge(route, tokens().t2, tokens().well_hi)
}

fn badge(route: RouteId, ink: Color, fill: Color) -> El {
    let label = match route {
        RouteId::Local => "Local",
        RouteId::SpotifyLibrespot | RouteId::SpotifyWeb => "Spotify",
        RouteId::AppleMusickit => "Apple Music",
        RouteId::YoutubeMusic => "YouTube",
    };
    el().key(format!("route-badge-{}", route.as_str()))
        .label(route_label(route))
        .help(route_label(route))
        .px(7.0)
        .h(19.0)
        .radius(5.0)
        .center()
        .fill(fill)
        .child(text(label).font(font::micro(650.0)).color(ink).single_line())
}

/// One of a few to choose from. The chosen one is paper with dark ink.
pub fn toggle_chip(
    ui: &Ui,
    key: impl Into<String>,
    label: impl Into<std::rc::Rc<str>>,
    selected: bool,
    action: impl Fn(&mut Ui, &mut Tx) + 'static,
) -> El {
    let t = tokens();
    let label = label.into();
    let (paper, dark) = (ui.paper(), ui.accent_ink());
    let (ink, ink_under_pointer) = if selected { (dark, dark) } else { (t.t2, t.t1) };
    el().key(key.into())
        .role("button")
        .label(label.to_string())
        .checked(selected)
        .focusable(true)
        .cursor(Cursor::Pointer)
        .h(30.0)
        .px(14.0)
        .radius(15.0)
        .center()
        .fill(if selected { paper } else { t.well })
        .hover_fill(if selected { paper } else { t.well_hi })
        .hover_group()
        .press_scale(0.96)
        .press_motion(motion::PRESS, motion::PRESS)
        // At once, like the page under it: dark words on paper turning into light ones on black vanish halfway.
        .motion(rune::Spring::NONE)
        .focus_ring(2.0, 2.0, t.focus_ring)
        .child(
            text(label.clone()).font(font::small(650.0)).color(ink).group_color(ink_under_pointer).motion(rune::Spring::NONE).single_line(),
        )
        .on_press(action)
}

/// The track-list toolbar: leading content (normally the capsule filter), trailing controls.
pub fn toolbar(leading: El, trailing: El) -> El {
    row().key("list-toolbar").w_full().center_y().justify_between().gap(12.0).px(4.0).mb(10.0).child(leading).child(trailing)
}
