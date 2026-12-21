//! Icons compiled into the binary and served to gpui's `svg()` element.
//! From Lucide (ISC License, see third_party/), drawn at stroke 1.5 and
//! tinted at render time.

use std::borrow::Cow;

use anyhow::Result;
use gpui::{AssetSource, SharedString};

pub struct Assets;

/// The app icon, drawn on the first screen and written for the desktop menu.
pub const APP_ICON_PNG: &[u8] = include_bytes!("../assets/rosier-1024.png");

/// The app icon already scaled for the sizes the window draws it at: the
/// 1024 px master takes a frame's time to decode and shrink.
pub const APP_ICON_SMALL: [(u32, &[u8]); 2] =
    [(36, include_bytes!("../assets/rosier-36.png")), (128, include_bytes!("../assets/rosier-128.png"))];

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
    Book => "book",
    Ribbon => "ribbon",
    RibbonOutline => "ribbon-outline",
    Captions => "captions",
    Check => "check",
    Chevron => "chevron",
    Close => "close",
    Fade => "fade",
    Film => "film",
    Fit => "fit",
    Folder => "folder",
    FolderTree => "folder-tree",
    Fullscreen => "fullscreen",
    Grid => "grid",
    Justified => "justified",
    Eye => "eye",
    EyeOff => "eye-off",
    Heart => "heart",
    HeartFill => "heart-fill",
    Help => "help",
    Image => "image",
    Info => "info",
    Languages => "languages",
    Library => "library",
    Lock => "lock",
    Link => "link",
    Copy => "copy",
    Minus => "minus",
    Monitor => "monitor",
    Moon => "moon",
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
    Shuffle => "shuffle",
    Sidebar => "sidebar",
    Star => "star",
    StarFill => "star-fill",
    Split1 => "split1",
    Split2 => "split2",
    Split2v => "split2v",
    Split4 => "split4",
    Sun => "sun",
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
