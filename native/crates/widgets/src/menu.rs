//! Anchored menus and context menus.
//!
//! Menus are data (`MenuSpec` plus [`MenuItem`]s), so a row can describe its context menu while
//! the caller appends actions. The open menu is drawn by the overlay hook [`crate::install`]
//! registers. Use [`menu_button`] for a select-style trigger and [`context_menu`] around any row
//! or card:
//!
//! ```rust,ignore
//! let spec = MenuSpec::new().item(MenuItem::new("Play Next").on_select(|ui, _| { /* … */ }));
//! let row = context_menu("track-menu", row, spec);
//! ```

use std::rc::Rc;

use cadence_glass::Glass;
use cadence_ui::{Ui, tokens, tokens::font, tokens::radius};
use rune::{Align, Anim, Color, El, Key, KeyEvent, PointerPress, Side, Transition, Tx, col, el, row, text};

use crate::motion;
use crate::state::{UiAction, WidgetsState};

/// A menu's rows. Cheap to clone: item actions are shared.
#[derive(Clone, Default)]
pub struct MenuSpec {
    /// Rows in display order.
    pub items: Vec<MenuItem>,
    /// Minimum panel width in points. Cadence menus default to 216.
    pub min_width: Option<f32>,
}

impl MenuSpec {
    /// An empty menu. Push rows with [`Self::item`] and [`Self::separator`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Add an item and return the menu, for builder-style construction.
    pub fn item(mut self, item: MenuItem) -> Self {
        self.items.push(item);
        self
    }

    /// Add a separator and return the menu.
    pub fn separator(mut self) -> Self {
        self.items.push(MenuItem::separator());
        self
    }

    /// Borrowed-item variant of [`Self::item`], for composing menus from row data.
    pub fn push(&mut self, item: MenuItem) {
        self.items.push(item);
    }

    /// Whether any selectable row exists. Empty or separator-only menus do not open.
    pub fn has_items(&self) -> bool {
        self.items.iter().any(|item| !item.separator)
    }
}

/// One row in a [`MenuSpec`].
///
/// ```rust,ignore
/// MenuItem::new("Remove from Queue")
///     .icon(Icon::Trash)
///     .shortcut("⌫")
///     .destructive()
///     .on_select(|ui, tx| { /* … */ })
/// ```
#[derive(Clone)]
pub struct MenuItem {
    /// Visible label.
    pub label: Rc<str>,
    /// Optional leading icon.
    pub icon: Option<crate::Icon>,
    /// Right-aligned shortcut hint, already formatted for the platform (`⌘Q`, `Ctrl+Q`).
    pub shortcut: Option<Rc<str>>,
    /// Dimmed and unselectable.
    pub disabled: bool,
    /// Red destructive style.
    pub destructive: bool,
    /// Trailing disclosure chevron. Submenus are represented in data now; nested opening is the
    /// caller's action until shell menus need it.
    pub submenu: bool,
    /// A checkmark before the icon gutter.
    pub checked: bool,
    pub(crate) separator: bool,
    pub(crate) action: Option<UiAction>,
}

impl MenuItem {
    /// A selectable row.
    pub fn new(label: impl Into<Rc<str>>) -> Self {
        Self {
            label: label.into(),
            icon: None,
            shortcut: None,
            disabled: false,
            destructive: false,
            submenu: false,
            checked: false,
            separator: false,
            action: None,
        }
    }

    /// A horizontal separator row.
    pub fn separator() -> Self {
        let mut item = Self::new("");
        item.separator = true;
        item
    }

    /// Leading icon.
    pub fn icon(mut self, icon: crate::Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// Shortcut hint text, right aligned.
    pub fn shortcut(mut self, shortcut: impl Into<Rc<str>>) -> Self {
        self.shortcut = Some(shortcut.into());
        self
    }

    /// Dim the row and ignore activation.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Destructive red label and icon.
    pub fn destructive(mut self) -> Self {
        self.destructive = true;
        self
    }

    /// Trailing submenu chevron.
    pub fn submenu(mut self) -> Self {
        self.submenu = true;
        self
    }

    /// Draw a check in the row's leading gutter.
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    /// The activation handler. The menu closes before it runs.
    pub fn on_select(mut self, action: impl Fn(&mut Ui, &mut Tx) + 'static) -> Self {
        self.action = Some(Rc::new(action));
        self
    }
}

fn widgets(ui: &mut Ui) -> &mut WidgetsState {
    ui.feature_mut::<WidgetsState>()
}

/// Open `menu` anchored to the element keyed `key`.
pub fn open_menu(ui: &mut Ui, key: impl Into<String>, menu: MenuSpec) {
    if menu.has_items() {
        widgets(ui).open(key.into(), None, menu);
    }
}

/// Close the open menu, if any. Normally callers do not need this; dismissal is built in.
pub fn close_menu(ui: &mut Ui) {
    widgets(ui).close();
}

/// Attach menu-opening behaviour to an already-built trigger element.
///
/// The trigger keeps its visual style. Use `press_on_down` so the menu is up before release,
/// matching the React menus.
pub fn menu_trigger(key: impl Into<String>, trigger: El, menu: MenuSpec) -> El {
    let key = key.into();
    let open_key = key.clone();
    trigger.press_on_down().on_press(move |ui: &mut Ui, tx: &mut Tx| {
        let was_open = ui.feature::<WidgetsState>().is_open(&open_key);
        if was_open {
            close_menu(ui);
        } else {
            open_menu(ui, open_key.clone(), menu.clone());
            tx.focus_when_shown(format!("menu-{open_key}-0"), false);
        }
    })
}

/// A small select-style menu button, used for pickers in toolbars and settings.
///
/// ```rust,ignore
/// menu_button("sort", "Sort: Name", sort_menu())
/// ```
pub fn menu_button(key: impl Into<String>, label: impl Into<Rc<str>>, menu: MenuSpec) -> El {
    let key = key.into();
    let t = tokens();
    let label = label.into();
    let body = row().center_y().gap(14.0).child(text(label).font(font::small(550.0)).color(t.t1).single_line()).child(crate::icon(
        crate::Icon::ChevronDown,
        12.0,
        t.t3,
    ));
    let trigger = el()
        .key(key.clone())
        .h(34.0)
        .px(12.0)
        .radius(radius::SM)
        .center()
        .fill(t.well)
        .hover_fill(t.well_hi)
        .hover_motion(motion::CONTROL, motion::CONTROL)
        .press_scale(0.98)
        .press_motion(crate::motion::PRESS, crate::motion::PRESS)
        .focus_ring(2.0, 2.0, t.focus_ring)
        .cursor(rune::Cursor::Pointer)
        .focusable(true)
        .child(body);
    menu_trigger(key, trigger, menu)
}

/// Attach a secondary-press context menu to `element`.
///
/// ```rust,ignore
/// context_menu("track-row-menu", row_el, MenuSpec::new().item(MenuItem::new("Play")))
/// ```
pub fn context_menu(key: impl Into<String>, element: El, menu: MenuSpec) -> El {
    let key = key.into();
    element.on_secondary_press(move |ui: &mut Ui, point: PointerPress, tx: &mut Tx| {
        if menu.has_items() {
            widgets(ui).open(key.clone(), Some((point.x, point.y)), menu.clone());
            tx.focus_when_shown(format!("menu-{key}-0"), false);
        }
    })
}

/// What lies on a piece of glass that opens: it comes up once the glass is most of the way there.
pub fn contents(ui: &Ui, on_glass: El) -> El {
    let arrives = if ui.moves() { Transition::opacity() } else { Transition::none() };
    on_glass
        .transition(Transition::asymmetric(arrives, Transition::none()))
        .enter_delay(if ui.moves() { 0.11 } else { 0.0 })
        .transition_opacity_motion(motion::MENU_FADE, Anim::INSTANT)
}

/// The glass of a floating menu, with its entrance. It opens out of the element keyed `from`, or
/// grows from its own corner. The caller anchors it, fills it with [`contents`] and closes it.
pub fn surface(ui: &Ui, key: impl Into<String>, from: Option<&str>) -> El {
    let panel = col().key(key.into()).radius(16.0).continuous_corners();
    let (panel, opening) = match from {
        Some(from) => (Glass::THICK.from(panel, &format!("menu-{from}"), from), Transition::none()),
        None => (
            Glass::THICK.on(panel, "menu"),
            if ui.moves() { Transition::scale(0.9).combined(Transition::opacity()) } else { Transition::none() },
        ),
    };
    panel
        .role("menu")
        .focus_group()
        // Moving through a menu's items must not activate them; Enter, Space or a click does.
        .no_focus_follows()
        .no_window_drag()
        .transition(opening)
        .transition_motion(motion::MENU_MOVE, motion::MENU_MOVE)
        .transition_opacity_motion(motion::MENU_FADE, motion::MENU_LEAVE)
}

/// Holds an open menu's surface over the window, and takes it away when the menu closes.
pub fn layer(ui: &Ui, key: impl Into<String>, panel: El) -> El {
    el().key(key.into())
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .raise()
        .transition(Transition::asymmetric(Transition::none(), if ui.moves() { Transition::opacity() } else { Transition::none() }))
        .transition_opacity_motion(Anim::INSTANT, motion::MENU_LEAVE)
        .child(panel)
}

/// Draws the open menu over the app. Registered by [`crate::install`].
pub(crate) fn overlay(ui: &Ui, _cx: &mut rune::Cx<Ui>) -> Option<El> {
    let surface = ui.feature::<WidgetsState>().surface.as_ref()?.clone();
    let menu_key = format!("menu-{}", surface.key);
    let panel_key = format!("{menu_key}-panel");
    let mut list = col().key(format!("{panel_key}-items")).w_full().padding(5.0);
    let mut selectable = 0usize;
    for (index, item) in surface.menu.items.iter().enumerate() {
        if item.separator {
            list =
                list.child(el().key(format!("{menu_key}-sep-{index}")).h(1.0).mx(10.0).my(4.0).fill(Color::WHITE.alpha(0.1)).a11y_hidden());
            continue;
        }
        let item_index = selectable;
        selectable += 1;
        list = list.child(menu_row(&menu_key, item_index, item));
    }
    let panel = self::surface(ui, panel_key, surface.point.is_none().then_some(surface.key.as_str()))
        .min_w(surface.menu.min_width.unwrap_or(216.0))
        .max_w(300.0)
        .origin(0.0, 0.0)
        .child(contents(ui, list))
        .focus_return(surface.key.clone())
        .on_escape(|ui: &mut Ui, _| close_menu(ui))
        .modal_tx(true, |ui: &mut Ui, tx: &mut Tx| {
            close_menu(ui);
            tx.instant();
        });

    let panel = match surface.point {
        Some((x, y)) => panel.absolute(x, y),
        None => panel.anchored_fit(surface.key.clone(), Side::Bottom, Align::Start, 4.0).anchored_round(),
    };

    Some(layer(ui, format!("{menu_key}-layer"), panel))
}

fn menu_row(menu_key: &str, item_index: usize, item: &MenuItem) -> El {
    let t = tokens();
    let key = format!("{menu_key}-{item_index}");
    let destructive = crate::buttons::destructive();
    let normal = if item.destructive { destructive } else { t.t1 };
    let dim = if item.destructive { destructive.alpha(0.62) } else { t.t4 };
    let color = if item.disabled { dim } else { normal };
    let icon_color = if item.destructive { color } else { t.on_glass };

    let has_leading = item.checked || item.icon.is_some();
    let mut leading = row().w(22.0).center_y().justify_center();
    if item.checked {
        leading = leading.child(crate::icon(crate::Icon::Check, 12.0, color));
    } else if let Some(icon) = item.icon {
        leading = leading.child(crate::icon(icon, 14.0, icon_color));
    }

    let mut trailing = row().center_y().gap(8.0);
    if let Some(shortcut) = &item.shortcut {
        trailing = trailing.child(text(shortcut.clone()).font(font::caption(450.0)).color(t.on_glass).single_line());
    }
    if item.submenu {
        trailing = trailing.child(crate::icon(crate::Icon::ChevronRight, 11.0, t.on_glass));
    }

    let mut row_el = row()
        .key(key.clone())
        .role("menuitem")
        .label(item.label.to_string())
        .w_full()
        .h(34.0)
        .px(10.0)
        .radius(11.0)
        .center_y()
        .gap(if has_leading { 6.0 } else { 0.0 })
        .children(has_leading.then_some(leading))
        .child(
            text(item.label.clone())
                .font(font::small(550.0))
                .color(color)
                .group_color(if item.destructive { destructive } else { t.t1 })
                .grow(1.0)
                .shrink()
                .truncate(),
        )
        .child(trailing)
        .hover_group()
        .hover_fill(t.glass_hover)
        .hover_motion(Anim::INSTANT, Anim::INSTANT)
        .focus_fill(t.glass_hover)
        .focusable(!item.disabled)
        .no_focus_ring();

    if item.disabled {
        row_el = row_el.opacity(0.65);
    } else {
        let item_action = item.action.clone();
        row_el = row_el.on_press(move |ui: &mut Ui, tx: &mut Tx| {
            close_menu(ui);
            if let Some(action) = item_action.clone() {
                action(ui, tx);
            }
        });
    }
    row_el
}

/// Keyboard helper for menus whose rows need bespoke keys beyond Rune's group navigation.
/// Returns true when `event` is a menu-navigation key, which callers can use to avoid handing the
/// same key to a global shortcut.
pub fn is_navigation_key(event: &KeyEvent) -> bool {
    matches!(event.key, Key::Up | Key::Down | Key::Home | Key::End | Key::Escape) && !event.mods.cmd && !event.mods.ctrl
}
