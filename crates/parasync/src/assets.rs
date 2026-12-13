//! Embedded assets: icons and the UI font.

use gpui::{App, AssetSource, Result, SharedString};
use std::borrow::Cow;

macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        const ICONS: &[(&str, &[u8])] = &[
            $((concat!("icons/", $name, ".svg"), include_bytes!(concat!("../assets/icons/", $name, ".svg")))),*
        ];
    };
}

icons!(
    "alert", "check", "chevron-down", "chevron-left", "chevron-right", "chevron-up", "close", "discover",
    "download", "drum", "drum-off", "folder", "import", "lanes", "library", "minus", "music", "pause", "play",
    "plus", "refresh", "restart", "search", "server", "settings", "trash",
);

pub const FONT_FAMILY: &str = "Inter";
/// Embedded so it exists on every platform; GPUI panics on unknown families
/// when no fallback font is installed (Android).
pub const MONO_FONT_FAMILY: &str = "JetBrains Mono";

const FONTS: &[&[u8]] = &[
    include_bytes!("../assets/fonts/Inter-Regular.otf"),
    include_bytes!("../assets/fonts/Inter-SemiBold.otf"),
    include_bytes!("../assets/fonts/Inter-Bold.otf"),
    include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf"),
];

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(ICONS.iter().find(|(p, _)| *p == path).map(|(_, data)| Cow::Borrowed(*data)))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(ICONS
            .iter()
            .filter(|(p, _)| p.starts_with(path))
            .map(|(p, _)| SharedString::from(*p))
            .collect())
    }
}

pub fn load_fonts(cx: &App) {
    let fonts = FONTS.iter().map(|f| Cow::Borrowed(*f)).collect();
    if let Err(err) = cx.text_system().add_fonts(fonts) {
        log::error!("could not load fonts: {err:#}");
    }
}

/// Icon names, so typos are compile errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Alert,
    Check,
    ChevronDown,
    ChevronLeft,
    ChevronRight,
    ChevronUp,
    Close,
    Discover,
    Download,
    Drum,
    DrumOff,
    Folder,
    Import,
    Lanes,
    Library,
    Minus,
    Music,
    Pause,
    Play,
    Plus,
    Refresh,
    Restart,
    Search,
    Server,
    Settings,
    Trash,
}

impl Icon {
    pub fn path(self) -> &'static str {
        match self {
            Icon::Alert => "icons/alert.svg",
            Icon::Check => "icons/check.svg",
            Icon::ChevronDown => "icons/chevron-down.svg",
            Icon::ChevronLeft => "icons/chevron-left.svg",
            Icon::ChevronRight => "icons/chevron-right.svg",
            Icon::ChevronUp => "icons/chevron-up.svg",
            Icon::Close => "icons/close.svg",
            Icon::Discover => "icons/discover.svg",
            Icon::Download => "icons/download.svg",
            Icon::Drum => "icons/drum.svg",
            Icon::DrumOff => "icons/drum-off.svg",
            Icon::Folder => "icons/folder.svg",
            Icon::Import => "icons/import.svg",
            Icon::Lanes => "icons/lanes.svg",
            Icon::Library => "icons/library.svg",
            Icon::Minus => "icons/minus.svg",
            Icon::Music => "icons/music.svg",
            Icon::Pause => "icons/pause.svg",
            Icon::Play => "icons/play.svg",
            Icon::Plus => "icons/plus.svg",
            Icon::Refresh => "icons/refresh.svg",
            Icon::Restart => "icons/restart.svg",
            Icon::Search => "icons/search.svg",
            Icon::Server => "icons/server.svg",
            Icon::Settings => "icons/settings.svg",
            Icon::Trash => "icons/trash.svg",
        }
    }
}
