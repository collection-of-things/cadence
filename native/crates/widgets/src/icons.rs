//! The Cadence icon catalog, using the path data of `apps/ui/src/icons.tsx`.
//!
//! Use [`icon`] for a tinted glyph and [`speaker_icon`] for the volume-dependent speaker.

use cadence_ui::Ui;
use rune::{Anim, Color, Curve, Easing, El, Transition, el};

/// One Cadence glyph. Variants that depend on state (filled star, speaker level, chevron
/// direction) are separate icons so the static catalog stays zero-allocation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Icon {
    Play,
    Pause,
    Next,
    Prev,
    Shuffle,
    Repeat,
    Speaker0,
    Speaker1,
    Speaker2,
    Speaker3,
    SpeakerMuted,
    Queue,
    Devices,
    Computer,
    Phone,
    Close,
    Up,
    Down,
    Plus,
    Minus,
    Search,
    Folder,
    Gear,
    Note,
    Home,
    Albums,
    Artist,
    Song,
    Sources,
    Star,
    StarFilled,
    Pin,
    PinFilled,
    Clock,
    ChevronUp,
    ChevronDown,
    ChevronLeft,
    ChevronRight,
    More,
    Lyrics,
    LibraryAdd,
    LibrarySaved,
    Sidebar,
    Layout,
    Collapse,
    Expand,
    Sort,
    Refresh,
    Check,
    Browse,
    Radio,
    AppleMusic,
    YoutubeMusic,
    LocalFiles,
    ThumbUp,
    Selector,
}

macro_rules! stroke_icon {
    ($name:ident, $body:expr) => {
        static $name: rune::Icon = rune::Icon { name: stringify!($name), view: 24.0, body: $body };
    };
}

stroke_icon!(
    PLAY,
    r#"<path d="M8 5.6v12.8a.65.65 0 0 0 1 .55l10.2-6.4a.65.65 0 0 0 0-1.1L9 5.05a.65.65 0 0 0-1 .55Z" fill="currentColor"/>"#
);
stroke_icon!(
    PAUSE,
    r#"<rect x="6.9" y="5" width="3.5" height="14" rx="1.1" fill="currentColor"/><rect x="13.6" y="5" width="3.5" height="14" rx="1.1" fill="currentColor"/>"#
);
stroke_icon!(
    NEXT,
    r#"<path d="M6 6.2v11.6a.5.5 0 0 0 .78.42l8.6-5.8a.5.5 0 0 0 0-.84l-8.6-5.8A.5.5 0 0 0 6 6.2Z" fill="currentColor"/><rect x="16.6" y="5.6" width="2.6" height="12.8" rx="1" fill="currentColor"/>"#
);
stroke_icon!(
    PREV,
    r#"<path d="M18 6.2v11.6a.5.5 0 0 1-.78.42l-8.6-5.8a.5.5 0 0 1 0-.84l8.6-5.8A.5.5 0 0 1 18 6.2Z" fill="currentColor"/><rect x="4.8" y="5.6" width="2.6" height="12.8" rx="1" fill="currentColor"/>"#
);
stroke_icon!(
    SHUFFLE,
    r#"<path d="M2.5 18h1.9c1.3 0 2.5-.6 3.3-1.7l6-8.6c.8-1.1 2-1.7 3.3-1.7h4.5" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/><path d="m17.5 2 4 4-4 4" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/><path d="M2.5 6h1.9c1.4 0 2.7.8 3.4 2" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/><path d="M21.5 18H17c-1.3 0-2.5-.6-3.3-1.7l-.5-.7" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/><path d="m17.5 14 4 4-4 4" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#
);
stroke_icon!(
    REPEAT,
    r#"<path d="m17 2 4 4-4 4" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/><path d="M3 11v-1a4 4 0 0 1 4-4h14" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/><path d="m7 22-4-4 4-4" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/><path d="M21 13v1a4 4 0 0 1-4 4H3" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#
);

const fn speaker_body(lit: usize) -> &'static str {
    // These four bodies are the React icon after its data-lit opacity rules have resolved.
    match lit {
        1 => concat!(
            r#"<path d="M11 5 6.5 9H3v6h3.5L11 19V5Z" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
            r#"<path d="M14.6 10a2.8 2.8 0 0 1 0 4" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
            r#"<path d="M16.9 7.7a6.1 6.1 0 0 1 0 8.6" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none" opacity="0.28"/>"#,
            r#"<path d="M19.2 5.4a9.4 9.4 0 0 1 0 13.2" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none" opacity="0.28"/>"#
        ),
        2 => concat!(
            r#"<path d="M11 5 6.5 9H3v6h3.5L11 19V5Z" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
            r#"<path d="M14.6 10a2.8 2.8 0 0 1 0 4" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
            r#"<path d="M16.9 7.7a6.1 6.1 0 0 1 0 8.6" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
            r#"<path d="M19.2 5.4a9.4 9.4 0 0 1 0 13.2" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none" opacity="0.28"/>"#
        ),
        3 => concat!(
            r#"<path d="M11 5 6.5 9H3v6h3.5L11 19V5Z" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
            r#"<path d="M14.6 10a2.8 2.8 0 0 1 0 4" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
            r#"<path d="M16.9 7.7a6.1 6.1 0 0 1 0 8.6" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
            r#"<path d="M19.2 5.4a9.4 9.4 0 0 1 0 13.2" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#
        ),
        _ => concat!(
            r#"<path d="M11 5 6.5 9H3v6h3.5L11 19V5Z" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#,
            r#"<path d="M14.6 10a2.8 2.8 0 0 1 0 4" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none" opacity="0.28"/>"#,
            r#"<path d="M16.9 7.7a6.1 6.1 0 0 1 0 8.6" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none" opacity="0.28"/>"#,
            r#"<path d="M19.2 5.4a9.4 9.4 0 0 1 0 13.2" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none" opacity="0.28"/>"#
        ),
    }
}

static SPEAKER0: rune::Icon = rune::Icon { name: "SPEAKER0", view: 24.0, body: speaker_body(0) };
static SPEAKER1: rune::Icon = rune::Icon { name: "SPEAKER1", view: 24.0, body: speaker_body(1) };
static SPEAKER2: rune::Icon = rune::Icon { name: "SPEAKER2", view: 24.0, body: speaker_body(2) };
static SPEAKER3: rune::Icon = rune::Icon { name: "SPEAKER3", view: 24.0, body: speaker_body(3) };
stroke_icon!(
    SPEAKERMUTED,
    r#"<path d="M11 5 6.5 9H3v6h3.5L11 19V5Z" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/><path d="m15.6 9.6 4.8 4.8M20.4 9.6l-4.8 4.8" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#
);

stroke_icon!(
    QUEUE,
    r#"<path d="M3.5 6.5h17M3.5 12h10M3.5 17.5h10" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/><path d="M16.8 11.4v5.7a.45.45 0 0 0 .7.38l4.3-2.85a.45.45 0 0 0 0-.76l-4.3-2.85a.45.45 0 0 0-.7.4Z" fill="currentColor"/>"#
);
stroke_icon!(
    DEVICES,
    r#"<rect x="3" y="4" width="10.5" height="16" rx="2.2" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/><circle cx="8.25" cy="13.6" r="2.6" stroke="currentColor" stroke-width="1.8" fill="none"/><circle cx="8.25" cy="7.6" r="0.6" fill="currentColor"/><rect x="16" y="7.5" width="5" height="12.5" rx="1.6" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#
);
stroke_icon!(
    COMPUTER,
    r#"<rect x="3" y="4.5" width="18" height="12" rx="2" stroke="currentColor" stroke-width="1.8" fill="none"/><path d="M8.5 20h7M12 16.5V20" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" fill="none"/>"#
);
stroke_icon!(
    PHONE,
    r#"<rect x="6.5" y="2.8" width="11" height="18.4" rx="2.4" stroke="currentColor" stroke-width="1.8" fill="none"/><path d="M10.5 17.8h3" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" fill="none"/>"#
);
stroke_icon!(
    CLOSE,
    r#"<path d="m6 6 12 12M18 6 6 18" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#
);
stroke_icon!(
    UP,
    r#"<path d="m6 14.5 6-6 6 6" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#
);
stroke_icon!(
    DOWN,
    r#"<path d="m6 9.5 6 6 6-6" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#
);
stroke_icon!(
    PLUS,
    r#"<path d="M12 5v14M5 12h14" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#
);
stroke_icon!(
    MINUS,
    r#"<path d="M5 12h14" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#
);
stroke_icon!(
    SEARCH,
    r#"<circle cx="11" cy="11" r="6.5" stroke="currentColor" stroke-width="1.8" fill="none"/><path d="m21 21-4.4-4.4" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" fill="none"/>"#
);
stroke_icon!(
    FOLDER,
    r#"<path d="M20 20a2 2 0 0 0 2-2V8a2 2 0 0 0-2-2h-7.9a2 2 0 0 1-1.7-.9L9.6 3.9A2 2 0 0 0 7.9 3H4a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2Z" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#
);
stroke_icon!(
    GEAR,
    r#"<path d="M12.22 2h-.44a2 2 0 0 0-2 2v.18a2 2 0 0 1-1 1.73l-.43.25a2 2 0 0 1-2 0l-.15-.08a2 2 0 0 0-2.73.73l-.22.38a2 2 0 0 0 .73 2.73l.15.1a2 2 0 0 1 1 1.72v.51a2 2 0 0 1-1 1.74l-.15.09a2 2 0 0 0-.73 2.73l.22.38a2 2 0 0 0 2.73.73l.15-.08a2 2 0 0 1 2 0l.43.25a2 2 0 0 1 1 1.73V20a2 2 0 0 0 2 2h.44a2 2 0 0 0 2-2v-.18a2 2 0 0 1 1-1.73l.43-.25a2 2 0 0 1 2 0l.15.08a2 2 0 0 0 2.73-.73l.22-.39a2 2 0 0 0-.73-2.73l-.15-.08a2 2 0 0 1-1-1.74v-.5a2 2 0 0 1 1-1.74l.15-.09a2 2 0 0 0 .73-2.73l-.22-.38a2 2 0 0 0-2.73-.73l-.15.08a2 2 0 0 1-2 0l-.43-.25a2 2 0 0 1-1-1.73V4a2 2 0 0 0-2-2Z" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/><circle cx="12" cy="12" r="3" stroke="currentColor" stroke-width="1.8" fill="none"/>"#
);
stroke_icon!(
    NOTE,
    r#"<path d="M9 18V5l12-2v13" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/><circle cx="6" cy="18" r="3" stroke="currentColor" stroke-width="1.8" fill="none"/><circle cx="18" cy="16" r="3" stroke="currentColor" stroke-width="1.8" fill="none"/>"#
);
stroke_icon!(
    HOME,
    r#"<path d="M4 10.2 12 4l8 6.2V19a1 1 0 0 1-1 1h-4.5v-5.5h-5V20H5a1 1 0 0 1-1-1v-8.8Z" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#
);
stroke_icon!(
    ALBUMS,
    r#"<rect x="4" y="8" width="16" height="12" rx="2.2" stroke="currentColor" stroke-width="1.8" fill="none"/><path d="M6.5 5h11M9 2.5h6" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" fill="none"/>"#
);
stroke_icon!(
    ARTIST,
    r#"<circle cx="9" cy="8.5" r="3.5" stroke="currentColor" stroke-width="1.8" fill="none"/><path d="M3 19.5c.6-3 3-5 6-5s5.4 2 6 5" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" fill="none"/><circle cx="17" cy="9.5" r="2.5" stroke="currentColor" stroke-width="1.8" fill="none"/><path d="M17 14.5c2.2 0 3.7 1.4 4 3.6" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" fill="none"/>"#
);
stroke_icon!(
    SONG,
    r#"<path d="M9 17.5V6l10-2v11.5" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/><circle cx="6.5" cy="17.5" r="2.5" stroke="currentColor" stroke-width="1.8" fill="none"/><circle cx="16.5" cy="15.5" r="2.5" stroke="currentColor" stroke-width="1.8" fill="none"/>"#
);
stroke_icon!(
    SOURCES,
    r#"<circle cx="12" cy="12" r="2" stroke="currentColor" stroke-width="1.8" fill="none"/><path d="M7.8 7.8a6 6 0 0 0 0 8.4M16.2 7.8a6 6 0 0 1 0 8.4M5 5a10 10 0 0 0 0 14M19 5a10 10 0 0 1 0 14" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" fill="none"/>"#
);
stroke_icon!(
    STAR,
    r#"<path d="m12 3.6 2.5 5.2 5.7.8-4.1 4 1 5.6L12 16.5l-5.1 2.7 1-5.6-4.1-4 5.7-.8L12 3.6Z" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#
);
stroke_icon!(
    STARFILLED,
    r#"<path d="m12 3.6 2.5 5.2 5.7.8-4.1 4 1 5.6L12 16.5l-5.1 2.7 1-5.6-4.1-4 5.7-.8L12 3.6Z" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="currentColor"/>"#
);
stroke_icon!(
    PIN,
    r#"<path d="M9 3.5h6l-1 5.5 3.5 3.5h-11L10 9 9 3.5Z" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/><path d="M12 12.5v8" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" fill="none"/>"#
);
stroke_icon!(
    PINFILLED,
    r#"<path d="M9 3.5h6l-1 5.5 3.5 3.5h-11L10 9 9 3.5Z" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="currentColor"/><path d="M12 12.5v8" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" fill="none"/>"#
);
stroke_icon!(
    CLOCK,
    r#"<circle cx="12" cy="12" r="8.5" stroke="currentColor" stroke-width="1.8" fill="none"/><path d="M12 7.5V12l3 2" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" fill="none"/>"#
);
stroke_icon!(
    CHEVUP,
    r#"<path d="m6 14.5 6-6 6 6" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#
);
stroke_icon!(
    CHEVDOWN,
    r#"<path d="m6 9.5 6 6 6-6" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#
);
stroke_icon!(
    CHEVLEFT,
    r#"<path d="m14.5 6-6 6 6 6" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#
);
stroke_icon!(
    CHEVRIGHT,
    r#"<path d="m9.5 6 6 6-6 6" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#
);
stroke_icon!(
    MORE,
    r#"<circle cx="5.5" cy="12" r="1.6" fill="currentColor"/><circle cx="12" cy="12" r="1.6" fill="currentColor"/><circle cx="18.5" cy="12" r="1.6" fill="currentColor"/>"#
);
stroke_icon!(
    LYRICS,
    r#"<path d="M5 4.5h14a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2h-6.5L8 21v-3.5H5a2 2 0 0 1-2-2v-9a2 2 0 0 1 2-2Z" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/><path d="M9.6 8.4 8.4 11h1.8v2H7.8v-2.2l1-2.4h.8ZM14.6 8.4 13.4 11h1.8v2h-2.4v-2.2l1-2.4h.8Z" fill="currentColor"/>"#
);
stroke_icon!(
    LIBRARYADD,
    r#"<circle cx="12" cy="12" r="8.5" stroke="currentColor" stroke-width="1.8" fill="none"/><path d="M12 8.2v7.6M8.2 12h7.6" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" fill="none"/>"#
);
stroke_icon!(
    LIBRARYSAVED,
    r#"<circle cx="12" cy="12" r="8.5" stroke="currentColor" stroke-width="1.8" fill="none"/><path d="m8.2 12.3 2.6 2.6 5-5.4" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#
);
stroke_icon!(
    LAYOUT,
    r#"<rect x="3.2" y="4.4" width="8.2" height="8.2" rx="2" stroke="currentColor" stroke-width="1.7" fill="none"/><path d="M15.2 6h5.4M15.2 11h3.6M3.4 17h17.2M3.4 20.4h9.6" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" fill="none"/>"#
);
stroke_icon!(
    SIDEBAR,
    r#"<rect x="3.5" y="4.5" width="17" height="15" rx="2.5" stroke="currentColor" stroke-width="1.8" fill="none"/><path d="M9 4.8v14.4M5.8 8.2h1M5.8 10.6h1" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" fill="none"/>"#
);
stroke_icon!(
    COLLAPSE,
    r#"<path d="M14 4v6h6M10 20v-6H4M14 10l6.5-6.5M10 14l-6.5 6.5" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#
);
stroke_icon!(
    EXPAND,
    r#"<path d="M15 4h5v5M9 20H4v-5M20 4l-7 7M4 20l7-7" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#
);
stroke_icon!(
    SORT,
    r#"<path d="M7 4v15m0 0-3-3m3 3 3-3M13 6h7M13 11h5M13 16h3" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#
);
stroke_icon!(
    REFRESH,
    r#"<path d="M19.5 12a7.5 7.5 0 1 1-2.2-5.3" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" fill="none"/><path d="M19.5 4v4h-4" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#
);
stroke_icon!(
    CHECK,
    r#"<path d="m5 12.5 4.5 4.5L19 7.5" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#
);
stroke_icon!(
    BROWSE,
    r#"<circle cx="12" cy="12" r="8.4" stroke="currentColor" stroke-width="1.8" fill="none"/><path d="m15.4 8.6-2 4.8-4.8 2 2-4.8Z" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#
);
stroke_icon!(
    RADIO,
    r#"<rect x="4" y="9" width="16" height="10" rx="2" stroke="currentColor" stroke-width="1.8" fill="none"/><path d="m5.4 9 11-4.4M9 14.6h.01M12 14.6h6M9 17h.01M12 17h6" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" fill="none"/>"#
);
// The marks on the service tiles: filled, so that they hold up at 11 px.
stroke_icon!(
    APPLEMUSIC,
    r#"<path d="M9.2 17.6V6.4l10-2.2v11.4" stroke="currentColor" stroke-width="2.3" stroke-linecap="round" stroke-linejoin="round" fill="none"/><path d="M9.2 7.6l10-2.2V4.2l-10 2.2Z" stroke="currentColor" stroke-width="2" stroke-linejoin="round" fill="currentColor"/><ellipse cx="6.6" cy="17.7" rx="3.5" ry="3" fill="currentColor"/><ellipse cx="16.6" cy="15.7" rx="3.5" ry="3" fill="currentColor"/>"#
);
stroke_icon!(
    YOUTUBEMUSIC,
    r#"<circle cx="12" cy="12" r="8.6" stroke="currentColor" stroke-width="1.9" fill="none"/><path d="M9.9 8.5v7a.5.5 0 0 0 .76.43l5.7-3.5a.5.5 0 0 0 0-.86l-5.7-3.5a.5.5 0 0 0-.76.43Z" fill="currentColor"/>"#
);
stroke_icon!(
    LOCALFILES,
    r#"<path d="M20 19.5a2 2 0 0 0 2-2V8.4a2 2 0 0 0-2-2h-7.7a2 2 0 0 1-1.6-.8l-.9-1.2a2 2 0 0 0-1.6-.9H4a2 2 0 0 0-2 2v12a2 2 0 0 0 2 2Z" fill="currentColor"/>"#
);
stroke_icon!(
    THUMBUP,
    r#"<path d="M7 10.5v10H4.6a1.6 1.6 0 0 1-1.6-1.6v-6.8a1.6 1.6 0 0 1 1.6-1.6ZM7 10.5l3.9-7.1a2.3 2.3 0 0 1 2.9 2.9l-1 3.2h6a2 2 0 0 1 2 2.4l-1.3 7a2 2 0 0 1-2 1.6H7" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#
);
stroke_icon!(
    SELECTOR,
    r#"<path d="m7.5 9.5 4.5-4.6 4.5 4.6M7.5 14.5l4.5 4.6 4.5-4.6" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" fill="none"/>"#
);
impl Icon {
    /// The static Rune icon behind this variant.
    pub fn source(self) -> &'static rune::Icon {
        match self {
            Self::Play => &PLAY,
            Self::Pause => &PAUSE,
            Self::Next => &NEXT,
            Self::Prev => &PREV,
            Self::Shuffle => &SHUFFLE,
            Self::Repeat => &REPEAT,
            Self::Speaker0 => &SPEAKER0,
            Self::Speaker1 => &SPEAKER1,
            Self::Speaker2 => &SPEAKER2,
            Self::Speaker3 => &SPEAKER3,
            Self::SpeakerMuted => &SPEAKERMUTED,
            Self::Queue => &QUEUE,
            Self::Devices => &DEVICES,
            Self::Computer => &COMPUTER,
            Self::Phone => &PHONE,
            Self::Close => &CLOSE,
            Self::Up => &UP,
            Self::Down => &DOWN,
            Self::Plus => &PLUS,
            Self::Minus => &MINUS,
            Self::Search => &SEARCH,
            Self::Folder => &FOLDER,
            Self::Gear => &GEAR,
            Self::Note => &NOTE,
            Self::Home => &HOME,
            Self::Albums => &ALBUMS,
            Self::Artist => &ARTIST,
            Self::Song => &SONG,
            Self::Sources => &SOURCES,
            Self::Star => &STAR,
            Self::StarFilled => &STARFILLED,
            Self::Pin => &PIN,
            Self::PinFilled => &PINFILLED,
            Self::Clock => &CLOCK,
            Self::ChevronUp => &CHEVUP,
            Self::ChevronDown => &CHEVDOWN,
            Self::ChevronLeft => &CHEVLEFT,
            Self::ChevronRight => &CHEVRIGHT,
            Self::More => &MORE,
            Self::Lyrics => &LYRICS,
            Self::LibraryAdd => &LIBRARYADD,
            Self::LibrarySaved => &LIBRARYSAVED,
            Self::Sidebar => &SIDEBAR,
            Self::Layout => &LAYOUT,
            Self::Collapse => &COLLAPSE,
            Self::Expand => &EXPAND,
            Self::Sort => &SORT,
            Self::Refresh => &REFRESH,
            Self::Check => &CHECK,
            Self::Browse => &BROWSE,
            Self::Radio => &RADIO,
            Self::AppleMusic => &APPLEMUSIC,
            Self::YoutubeMusic => &YOUTUBEMUSIC,
            Self::LocalFiles => &LOCALFILES,
            Self::ThumbUp => &THUMBUP,
            Self::Selector => &SELECTOR,
        }
    }
}

/// Plus glyph that becomes an accent check after an add-to-queue/library action. Only the check
/// enters with the React `AddGlyph` fade/scale; changing back to plus is instant, as it is in
/// `motion.css`. `color` is the plus's, `accent` the check's: the open page's own, where it has one.
///
/// ```rust,ignore
/// add_glyph(ui, added, 16.0, tokens().t2, ui.accent())
/// ```
pub fn add_glyph(ui: &Ui, added: bool, size: f32, color: Color, accent: Color) -> El {
    let mut glyph = el().key(if added { "add-glyph-added" } else { "add-glyph-add" }).size(size, size).center().a11y_hidden().child(icon(
        if added { Icon::Check } else { Icon::Plus },
        size,
        if added { accent } else { color },
    ));
    if added && ui.moves() {
        glyph = glyph
            .transition(Transition::scale(0.8).combined(Transition::opacity()))
            .transition_motion(Anim::new(Curve::tween(0.14, Easing::EASE_OUT)), Anim::new(Curve::tween(0.14, Easing::EASE_OUT)))
            .origin(0.5, 0.5);
    }
    glyph
}

/// A tinted icon, `size` points square.
///
/// ```ignore
/// icon(Icon::Search, 18.0, tokens().t3)
/// ```
pub fn icon(which: Icon, size: f32, color: Color) -> El {
    rune::icon(which.source(), size).color(color)
}

/// The speaker icon for a volume level in `0.0..=1.0`; `muted` swaps the waves for the cross.
pub fn speaker_icon(level: f32, muted: bool) -> Icon {
    if muted || level <= 0.0 {
        Icon::SpeakerMuted
    } else if level < 1.0 / 3.0 {
        Icon::Speaker1
    } else if level < 2.0 / 3.0 {
        Icon::Speaker2
    } else {
        Icon::Speaker3
    }
}
