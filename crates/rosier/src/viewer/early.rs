//! The picture given on the command line, decoded while the window opens.

use std::path::PathBuf;
use std::time::Instant;

use super::decode::{self, decode_ready};
use super::{PRESS_HELD, view_long};

/// How long a video pressed in the library waits, paused, for the button to come up.
const VIDEO_PRESS_HELD: std::time::Duration = std::time::Duration::from_secs(10);
use crate::db;
use crate::pane::{Pane, Ready};
use rosier_media::media::{Entry, Kind};
use rosier_media::video::{Msg, Video};

/// Long side the early picture decodes at, a full HD screen's.
const EARLY_LONG: u32 = 1920;

/// The picture or book given on the command line, decoding on its own thread
/// from the moment rosier starts. The window and the library take long enough
/// that it is usually ready when its pane asks for it.
///
/// A picture pressed in the library decodes the same way until the button is let
/// go, which opens it.
pub(crate) struct Early {
    pub(crate) entry: Entry,
    pub(super) what: EarlyFile,
    /// When it was pressed in the library.
    pub(crate) pressed: Option<Instant>,
}

pub(super) enum EarlyFile {
    Picture(async_channel::Receiver<anyhow::Result<Ready>>),
    Book(EarlyBook),
    Video(HeldVideo),
}

/// A video pressed in the library, opened paused until the button is let go. mpv takes about a
/// quarter of a second to its first frame, and most of a click is over by then.
pub(super) struct HeldVideo {
    pub(super) video: Video,
    pub(super) rx: async_channel::Receiver<Msg>,
    /// Where it was opened at, and whether it loops.
    pub(super) start: f64,
    pub(super) looping: bool,
}

pub(super) struct EarlyBook {
    /// Whether no library folder holds it, so nothing is known of it to wait
    /// for (the page reading stopped at, its layout).
    outside: async_channel::Receiver<bool>,
    pub(super) pages: async_channel::Receiver<anyhow::Result<Vec<String>>>,
    pub(super) first: EarlyPage,
}

/// A book's first page, decoded early.
pub(crate) struct EarlyPage {
    /// The page's path, there as soon as the book is listed.
    page: async_channel::Receiver<PathBuf>,
    rx: async_channel::Receiver<anyhow::Result<Ready>>,
}

impl Early {
    /// Starts decoding the first file in `args`.
    ///
    /// The window's size is not known yet, so the decode fills a maximized full
    /// HD window (a JPEG costs about the same at that size as at a smaller one,
    /// other formats decode whole either way). A larger screen sharpens a
    /// picture after it shows and decodes a page itself.
    pub(crate) fn start(args: &[PathBuf], db_path: &std::path::Path) -> Option<Self> {
        let path = args.iter().find(|p| p.is_file())?;
        let path = rosier_media::media::canonical_or_original(path);
        let entry = rosier_media::media::entry(path.clone(), || std::fs::metadata(&path).ok())?;
        let early = entry.clone();
        let long = view_long(&Pane::empty()).max(EARLY_LONG);
        let db_path = db_path.to_path_buf();
        // A picture turned before (Ctrl+R) shows turned at once: the turns
        // are read here, before the library is.
        let load_turns = |conn: &rusqlite::Connection| {
            if let Ok(turns) = db::turns(conn) {
                rosier_media::turn::add_read(turns);
            }
        };
        let what = match entry.kind {
            Kind::Image => {
                let (tx, rx) = async_channel::bounded(1);
                std::thread::spawn(move || {
                    if let Ok(conn) = db::open(&db_path) {
                        load_turns(&conn);
                    }
                    tx.send_blocking(decode_ready(&entry, long))
                });
                EarlyFile::Picture(rx)
            }
            Kind::Book => {
                let (tell_outside, outside) = async_channel::bounded(1);
                let (tell_pages, pages) = async_channel::bounded(1);
                let (tell_page, page) = async_channel::bounded(1);
                let (tell_first, rx) = async_channel::bounded(1);
                let known = std::thread::spawn(move || {
                    // Not made here if there is none: that takes a while.
                    let conn = db_path.exists().then(|| db::open(&db_path).ok()).flatten();
                    let held = |c: &rusqlite::Connection| {
                        db::sources(c).map_or(true, |v| v.iter().any(|s| entry.path.starts_with(&s.path)))
                    };
                    let _ = tell_outside.send_blocking(!conn.as_ref().is_some_and(held));
                    if let Some(conn) = &conn {
                        load_turns(conn);
                    }
                    entry
                });
                let book = path;
                std::thread::spawn(move || {
                    let list = rosier_media::book::pages(&book);
                    let name = list.as_ref().ok().and_then(|v| v.first().cloned());
                    if let Some(name) = &name {
                        let _ = tell_page.send_blocking(book.join(name));
                    }
                    // Has a solid 7z unpacked from its first page on.
                    if let Ok(list) = &list {
                        rosier_media::book::wide_pages(&book, list, 1);
                    }
                    let _ = tell_pages.send_blocking(list);
                    let (Some(name), Ok(entry)) = (name, known.join()) else { return };
                    let page = rosier_media::book::page_entry(&entry, &name);
                    let ready = decode::decode_pages(std::slice::from_ref(&page), true, long, false);
                    let _ = tell_first.send_blocking(ready);
                });
                EarlyFile::Book(EarlyBook { outside, pages, first: EarlyPage { page, rx } })
            }
            Kind::Video => return None,
        };
        Some(Self { entry: early, what, pressed: None })
    }

    /// Whether it was pressed in the library and never opened.
    ///
    /// A video waits longer: it is a player, opened already, and one let go of while the button
    /// is still down would be opened again when it comes up. A new press takes its place.
    pub(crate) fn left(&self) -> bool {
        let held = if self.holds_video() { VIDEO_PRESS_HELD } else { PRESS_HELD };
        self.pressed.is_some_and(|at| at.elapsed() > held)
    }

    /// Whether it was read from the file as `entry` has it.
    pub(super) fn is_of(&self, entry: &Entry) -> bool {
        self.entry.path == entry.path && self.entry.same_version(entry)
    }

    /// Tells whether the pane can show it before the library is read. None
    /// means at once. A book's answer takes a look at the database.
    pub(crate) fn outside(&self) -> Option<async_channel::Receiver<bool>> {
        match &self.what {
            EarlyFile::Picture(_) | EarlyFile::Video(_) => None,
            EarlyFile::Book(book) => Some(book.outside.clone()),
        }
    }

    /// Whether it is a video, held paused.
    pub(crate) fn holds_video(&self) -> bool {
        matches!(self.what, EarlyFile::Video(_))
    }

    /// The video it holds paused, if it is one.
    #[cfg(test)]
    pub(crate) fn video(&self) -> Option<&Video> {
        match &self.what {
            EarlyFile::Video(held) => Some(&held.video),
            _ => None,
        }
    }
}

impl EarlyPage {
    /// The page, if it is the one of `view`, which shows it alone and
    /// uncropped at `long` or less. Another page, as of a book read before,
    /// does not wait for this one.
    pub(super) async fn take(self, view: &[rosier_media::media::Entry], long: u32, crop: bool) -> Option<Ready> {
        let [page] = view else { return None };
        if crop || self.page.recv().await.ok()? != page.path {
            return None;
        }
        self.rx.recv().await.ok()?.ok().filter(|r| r.long >= long)
    }
}
