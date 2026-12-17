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

fn bytes(path: &str) -> Option<&'static [u8]> {
    Some(match path {
        "icons/book.svg" => include_bytes!("../assets/icons/book.svg"),
        "icons/ribbon.svg" => include_bytes!("../assets/icons/ribbon.svg"),
        "icons/ribbon-outline.svg" => include_bytes!("../assets/icons/ribbon-outline.svg"),
        "icons/captions.svg" => include_bytes!("../assets/icons/captions.svg"),
        "icons/check.svg" => include_bytes!("../assets/icons/check.svg"),
        "icons/chevron.svg" => include_bytes!("../assets/icons/chevron.svg"),
        "icons/close.svg" => include_bytes!("../assets/icons/close.svg"),
        "icons/copy.svg" => include_bytes!("../assets/icons/copy.svg"),
        "icons/fade.svg" => include_bytes!("../assets/icons/fade.svg"),
        "icons/film.svg" => include_bytes!("../assets/icons/film.svg"),
        "icons/fit.svg" => include_bytes!("../assets/icons/fit.svg"),
        "icons/folder.svg" => include_bytes!("../assets/icons/folder.svg"),
        "icons/fullscreen.svg" => include_bytes!("../assets/icons/fullscreen.svg"),
        "icons/grid.svg" => include_bytes!("../assets/icons/grid.svg"),
        "icons/justified.svg" => include_bytes!("../assets/icons/justified.svg"),
        "icons/eye.svg" => include_bytes!("../assets/icons/eye.svg"),
        "icons/eye-off.svg" => include_bytes!("../assets/icons/eye-off.svg"),
        "icons/heart.svg" => include_bytes!("../assets/icons/heart.svg"),
        "icons/heart-fill.svg" => include_bytes!("../assets/icons/heart-fill.svg"),
        "icons/help.svg" => include_bytes!("../assets/icons/help.svg"),
        "icons/image.svg" => include_bytes!("../assets/icons/image.svg"),
        "icons/info.svg" => include_bytes!("../assets/icons/info.svg"),
        "icons/languages.svg" => include_bytes!("../assets/icons/languages.svg"),
        "icons/library.svg" => include_bytes!("../assets/icons/library.svg"),
        "icons/lock.svg" => include_bytes!("../assets/icons/lock.svg"),
        "icons/link.svg" => include_bytes!("../assets/icons/link.svg"),
        "icons/minus.svg" => include_bytes!("../assets/icons/minus.svg"),
        "icons/more.svg" => include_bytes!("../assets/icons/more.svg"),
        "icons/mute.svg" => include_bytes!("../assets/icons/mute.svg"),
        "icons/next.svg" => include_bytes!("../assets/icons/next.svg"),
        "icons/pause.svg" => include_bytes!("../assets/icons/pause.svg"),
        "icons/pip.svg" => include_bytes!("../assets/icons/pip.svg"),
        "icons/play.svg" => include_bytes!("../assets/icons/play.svg"),
        "icons/plus.svg" => include_bytes!("../assets/icons/plus.svg"),
        "icons/prev.svg" => include_bytes!("../assets/icons/prev.svg"),
        "icons/in-order.svg" => include_bytes!("../assets/icons/in-order.svg"),
        "icons/repeat.svg" => include_bytes!("../assets/icons/repeat.svg"),
        "icons/repeat-one.svg" => include_bytes!("../assets/icons/repeat-one.svg"),
        "icons/shuffle.svg" => include_bytes!("../assets/icons/shuffle.svg"),
        "icons/sidebar.svg" => include_bytes!("../assets/icons/sidebar.svg"),
        "icons/split1.svg" => include_bytes!("../assets/icons/split1.svg"),
        "icons/star.svg" => include_bytes!("../assets/icons/star.svg"),
        "icons/star-fill.svg" => include_bytes!("../assets/icons/star-fill.svg"),
        "icons/split2.svg" => include_bytes!("../assets/icons/split2.svg"),
        "icons/split2v.svg" => include_bytes!("../assets/icons/split2v.svg"),
        "icons/split4.svg" => include_bytes!("../assets/icons/split4.svg"),
        "icons/tiles-large.svg" => include_bytes!("../assets/icons/tiles-large.svg"),
        "icons/tiles-small.svg" => include_bytes!("../assets/icons/tiles-small.svg"),
        "icons/timer.svg" => include_bytes!("../assets/icons/timer.svg"),
        "icons/volume.svg" => include_bytes!("../assets/icons/volume.svg"),
        _ => return None,
    })
}

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(bytes(path).map(Cow::Borrowed))
    }

    fn list(&self, _path: &str) -> Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

/// Icon names, so a typo is a compile error instead of a blank square.
#[derive(Clone, Copy)]
pub enum Icon {
    Book,
    Ribbon,
    RibbonOutline,
    Captions,
    Check,
    Chevron,
    Close,
    Fade,
    Film,
    Fit,
    Folder,
    Fullscreen,
    Grid,
    Justified,
    Eye,
    EyeOff,
    Heart,
    HeartFill,
    Help,
    Image,
    Info,
    Languages,
    Library,
    Lock,
    Link,
    Copy,
    Minus,
    Mute,
    Next,
    Pause,
    Pip,
    Play,
    Plus,
    More,
    Prev,
    InOrder,
    Repeat,
    RepeatOne,
    Shuffle,
    Sidebar,
    Star,
    StarFill,
    Split1,
    Split2,
    Split2v,
    Split4,
    TilesLarge,
    TilesSmall,
    Timer,
    Volume,
}

impl Icon {
    pub fn path(self) -> &'static str {
        match self {
            Icon::Book => "icons/book.svg",
            Icon::Captions => "icons/captions.svg",
            Icon::Check => "icons/check.svg",
            Icon::Chevron => "icons/chevron.svg",
            Icon::Close => "icons/close.svg",
            Icon::Fade => "icons/fade.svg",
            Icon::Film => "icons/film.svg",
            Icon::Fit => "icons/fit.svg",
            Icon::Folder => "icons/folder.svg",
            Icon::Fullscreen => "icons/fullscreen.svg",
            Icon::Grid => "icons/grid.svg",
            Icon::Justified => "icons/justified.svg",
            Icon::Eye => "icons/eye.svg",
            Icon::EyeOff => "icons/eye-off.svg",
            Icon::Ribbon => "icons/ribbon.svg",
            Icon::RibbonOutline => "icons/ribbon-outline.svg",
            Icon::Heart => "icons/heart.svg",
            Icon::HeartFill => "icons/heart-fill.svg",
            Icon::Help => "icons/help.svg",
            Icon::Image => "icons/image.svg",
            Icon::Info => "icons/info.svg",
            Icon::Languages => "icons/languages.svg",
            Icon::Library => "icons/library.svg",
            Icon::Lock => "icons/lock.svg",
            Icon::Link => "icons/link.svg",
            Icon::Copy => "icons/copy.svg",
            Icon::Minus => "icons/minus.svg",
            Icon::Mute => "icons/mute.svg",
            Icon::Next => "icons/next.svg",
            Icon::Pause => "icons/pause.svg",
            Icon::Pip => "icons/pip.svg",
            Icon::Play => "icons/play.svg",
            Icon::Plus => "icons/plus.svg",
            Icon::More => "icons/more.svg",
            Icon::Prev => "icons/prev.svg",
            Icon::InOrder => "icons/in-order.svg",
            Icon::Repeat => "icons/repeat.svg",
            Icon::RepeatOne => "icons/repeat-one.svg",
            Icon::Shuffle => "icons/shuffle.svg",
            Icon::Sidebar => "icons/sidebar.svg",
            Icon::Star => "icons/star.svg",
            Icon::StarFill => "icons/star-fill.svg",
            Icon::Split1 => "icons/split1.svg",
            Icon::Split2 => "icons/split2.svg",
            Icon::Split2v => "icons/split2v.svg",
            Icon::Split4 => "icons/split4.svg",
            Icon::TilesLarge => "icons/tiles-large.svg",
            Icon::TilesSmall => "icons/tiles-small.svg",
            Icon::Timer => "icons/timer.svg",
            Icon::Volume => "icons/volume.svg",
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_icon_resolves() {
        use super::*;
        for p in [
            Icon::Captions,
            Icon::Check,
            Icon::Chevron,
            Icon::Close,
            Icon::Fade,
            Icon::Film,
            Icon::Fit,
            Icon::Folder,
            Icon::Fullscreen,
            Icon::Grid,
            Icon::Justified,
            Icon::Eye,
            Icon::EyeOff,
            Icon::Heart,
            Icon::HeartFill,
            Icon::Image,
            Icon::Info,
            Icon::Library,
            Icon::Lock,
            Icon::Link,
            Icon::Copy,
            Icon::Minus,
            Icon::Mute,
            Icon::Next,
            Icon::Pause,
            Icon::Pip,
            Icon::Play,
            Icon::Plus,
            Icon::More,
            Icon::Prev,
            Icon::InOrder,
            Icon::Repeat,
            Icon::RepeatOne,
            Icon::Shuffle,
            Icon::Sidebar,
            Icon::Star,
            Icon::StarFill,
            Icon::Split1,
            Icon::Split2,
            Icon::Split2v,
            Icon::Split4,
            Icon::TilesLarge,
            Icon::TilesSmall,
            Icon::Timer,
            Icon::Volume,
        ] {
            assert!(bytes(p.path()).is_some(), "{}", p.path());
        }
    }
}
