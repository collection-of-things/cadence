//! The shared per-window widget state `widgets::install` adds to [`Ui`].

use std::rc::Rc;

use rune::Tx;

use crate::hero::HeroMotion;
use crate::menu::MenuSpec;
use crate::shelf::ShelfEdges;

/// Shared activation handler stored by menu rows and composite widgets.
pub(crate) type UiAction = std::rc::Rc<dyn Fn(&mut cadence_ui::Ui, &mut Tx)>;

/// One open anchored surface. Menus are the only user today; popovers share the shape.
pub(crate) struct OpenSurface {
    /// The trigger key the surface anchors to.
    pub key: String,
    /// Window point for context menus. `None` anchors beside the trigger element.
    pub point: Option<(f32, f32)>,
    pub menu: MenuSpec,
}

/// State shared by controls whose interaction crosses views: the menu currently open.
pub struct WidgetsState {
    pub(crate) lookup: u64,
    pub(crate) surface: Option<Rc<OpenSurface>>,
    /// Last measured scroll edges of each shelf rail, keyed by the shelf's key. Shelves measure
    /// after layout and rebuild once when an edge answer changes, as the React shelf's
    /// ResizeObserver state does.
    pub(crate) shelves: std::collections::HashMap<String, ShelfEdges>,
    /// Where the scroll has the open page's header picture, and the key of the page whose name
    /// has scrolled away.
    pub(crate) hero: HeroMotion,
    /// How far the open album's record is out of its sleeve, and whose record it is.
    pub(crate) record_out: rune::Live<[f32; 2]>,
    pub(crate) record_page: std::cell::RefCell<String>,
    pub(crate) play_source: Option<(String, usize)>,
    pub(crate) landing: Option<String>,
    pub(crate) hero_gone: Option<String>,
}

impl WidgetsState {
    pub(crate) fn new() -> Self {
        Self {
            lookup: 0,
            play_source: None,
            landing: None,
            surface: None,
            shelves: std::collections::HashMap::new(),
            hero: HeroMotion::new(),
            record_out: rune::Live::new([0.0, 0.0]),
            record_page: std::cell::RefCell::default(),
            hero_gone: None,
        }
    }

    pub(crate) fn open(&mut self, key: String, point: Option<(f32, f32)>, menu: MenuSpec) {
        self.surface = Some(Rc::new(OpenSurface { key, point, menu }));
    }

    pub(crate) fn close(&mut self) {
        self.surface = None;
    }

    /// Whether the surface keyed `key` is open.
    pub fn is_open(&self, key: &str) -> bool {
        self.surface.as_ref().is_some_and(|surface| surface.key == key)
    }
}
