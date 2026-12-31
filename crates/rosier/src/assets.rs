//! Icons compiled into the binary and served to gpui's `svg()` element.
//!
//! They are from Lucide (ISC License, see third_party/), drawn at stroke 1.5
//! and tinted at render time.

use std::borrow::Cow;

use anyhow::Result;
use gpui::{AssetSource, SharedString};

pub struct Assets;

/// The app icon already scaled for the sizes the window draws it at, as the
/// 1024 px master takes a frame's time to decode and shrink.
pub const APP_ICON_SMALL: [(u32, &[u8]); 2] =
    [(32, include_bytes!("../assets/rosier-32.png")), (128, include_bytes!("../assets/rosier-128.png"))];

/// Declares the icons once: the `Icon` names, the path gpui asks for and the
/// SVG compiled in for it.
macro_rules! icons {
    ($($name:ident => $file:literal,)*) => {
        /// Icon names, so a typo is a compile error instead of a blank square.
        #[derive(Clone, Copy)]
        pub enum Icon {
            $($name,)*
        }

        impl Icon {
            #[cfg(test)]
            const ALL: &[Icon] = &[$(Icon::$name,)*];

            pub fn path(self) -> &'static str {
                match self {
                    $(Icon::$name => concat!("icons/", $file, ".svg"),)*
                }
            }
        }

        fn bytes(path: &str) -> Option<&'static [u8]> {
            $(
                if path == concat!("icons/", $file, ".svg") {
                    return Some(include_bytes!(concat!("../assets/icons/", $file, ".svg")));
                }
            )*
            None
        }
    };
}

icons! {
    Board => "board",
    Undo => "undo",
    Redo => "redo",
    LockOpen => "lock-open",
    Pin => "pin",
    Note => "note",
    Tag => "tag",
    Tidy => "tidy",
    PanelLeft => "panel-left",
    PanelLeftOff => "panel-left-off",
    PanelRight => "panel-right",
    PanelRightOff => "panel-right-off",
    Attach => "attach",
    ToFront => "to-front",
    Turn => "turn",
    Mirror => "mirror",
    Gray => "gray",
    FitWhole => "fit-whole",
    FitFill => "fit-fill",
    FitStretch => "fit-stretch",
    FitActual => "fit-actual",
    FitSharp => "fit-sharp",
    PageOne => "page-one",
    PagePair => "page-pair",
    PageCover => "page-cover",
    PageScroll => "page-scroll",
    PageRtl => "page-rtl",
    PageLtr => "page-ltr",
    PageShift => "page-shift",
    PageCrop => "page-crop",
    PageHalves => "page-halves",
    ToBack => "to-back",
    BookCrop => "book-crop",
    BookHalves => "book-halves",
    BookSharp => "book-sharp",
    PromptSearch => "prompt-search",
    RawJpeg => "raw-jpeg",
    Burst => "burst",
    SetFavorites => "set-favorites",
    SetFavoritesOn => "set-favorites-on",
    SetStars => "set-stars",
    SetStarsOn => "set-stars-on",
    SetTags => "set-tags",
    SetFolderColors => "set-folder-colors",
    SetDotRed => "set-dot-red",
    SetDotBlue => "set-dot-blue",
    SetDotGreen => "set-dot-green",
    SetBoards => "set-boards",
    SetSeekFrames => "set-seek-frames",
    BookLtr => "book-ltr",
    BookOne => "book-one",
    BookPair => "book-pair",
    BookRtl => "book-rtl",
    BookScroll => "book-scroll",
    Book => "book",
    Bookmark => "bookmark",
    BookmarkFill => "bookmark-fill",
    Ribbon => "ribbon",
    RibbonOutline => "ribbon-outline",
    Captions => "captions",
    Check => "check",
    Chevron => "chevron",
    CircleDashed => "circle-dashed",
    Close => "close",
    Contents => "contents",
    External => "external",
    Fade => "fade",
    Film => "film",
    Fit => "fit",
    Folder => "folder",
    FolderTree => "folder-tree",
    Fullscreen => "fullscreen",
    Gear => "gear",
    Grid => "grid",
    Justified => "justified",
    OrientAll => "orient-all",
    OrientTall => "orient-tall",
    OrientWide => "orient-wide",
    OrientSquare => "orient-square",
    Eye => "eye",
    EyeOff => "eye-off",
    Heart => "heart",
    HeartFill => "heart-fill",
    Help => "help",
    Image => "image",
    Info => "info",
    Library => "library",
    Lock => "lock",
    Link => "link",
    Copy => "copy",
    Minus => "minus",
    Mute => "mute",
    Next => "next",
    Pause => "pause",
    Pip => "pip",
    Play => "play",
    Plus => "plus",
    More => "more",
    Prev => "prev",
    InOrder => "in-order",
    Repeat => "repeat",
    Search => "search",
    RepeatOne => "repeat-one",
    Scenes => "scenes",
    Settings => "settings",
    Shuffle => "shuffle",
    Star => "star",
    StarFill => "star-fill",
    Split1 => "split1",
    Split2 => "split2",
    Split2v => "split2v",
    Split4 => "split4",
    Store => "store",
    TilesLarge => "tiles-large",
    TilesSmall => "tiles-small",
    Timer => "timer",
    Volume => "volume",
}

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(bytes(path).map(Cow::Borrowed))
    }

    fn list(&self, _path: &str) -> Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_resolves() {
        for p in Icon::ALL {
            assert!(bytes(p.path()).is_some(), "{}", p.path());
        }
        assert!(bytes("icons/nope.svg").is_none());
    }

    #[test]
    fn the_small_app_icons_are_the_size_they_say() {
        for (size, png) in APP_ICON_SMALL {
            let icon = image::load_from_memory(png).unwrap();
            assert_eq!((icon.width(), icon.height()), (size, size));
        }
    }
}
