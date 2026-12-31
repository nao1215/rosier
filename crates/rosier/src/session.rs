//! What rosier remembers between runs, which is how the library was shown and
//! what each pane was showing, and what the settings window sets.
//!
//! It is kept as a small text file beside the database, one "key value" per
//! line, so an unknown or broken line costs only that setting.

use std::path::{Path, PathBuf};

use crate::library::PaneSource;
use crate::library::{Dir, KindFilter, ListOf, Orientation, Scope, SortBy, Subfolders};
use crate::prefs::{
    Background, Fit, Group, PanePreferences, PlayOrder, ScenesOf, Settings, TileMotion, clamp_interval,
};
use rosier_media::book::FirstView;
use rosier_media::video::MAX_VOLUME;

/// What rosier starts with the next time, one line each in the session file.
#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    pub scope: Scope,
    pub kind: KindFilter,
    pub orientation: Orientation,
    pub sort: SortBy,
    /// Which way `sort` runs; None for the list's own order.
    pub sort_dir: Option<Dir>,
    pub tile_size: f32,
    /// The grid keeps pictures in shape, packed into rows.
    pub justified: bool,
    pub sidebar: bool,
    /// Light or dark as chosen in the settings; None follows the system.
    pub light: Option<bool>,
    pub sidebar_w: f32,
    /// Pictures cross-fade into the next one.
    pub fade: bool,
    /// Zooming or panning one pane does the same in the others.
    pub sync_view: bool,
    pub sync_settings: bool,
    /// Book pages are shown without their margins.
    pub crop_margins: bool,
    /// Wide book pages are shown as their two halves.
    pub split_wide: bool,
    pub settings: Settings,
    pub split: usize,
    pub split_side: bool,
    /// The player was on screen (not the library).
    pub in_player: bool,
    /// Where the main window was.
    pub window: Option<WindowPlace>,
    /// Where the board's window is, when it is open.
    pub board: Option<[i32; 4]>,
    pub board_side: BoardSide,
    pub focused: usize,
    /// One per pane; None for a pane showing nothing.
    pub panes: Vec<Option<PaneState>>,
}

/// Where the main window was: x, y, width and height, whether it was maximized, and the screen
/// it was on, as macOS gives each screen's places from its own corner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowPlace {
    pub at: [i32; 4],
    pub maximized: bool,
    pub screen: Option<String>,
}

/// The board beside the library.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BoardSide {
    /// It is a window of its own instead.
    pub apart: bool,
    pub open: bool,
    /// Its width, or 0 when it was never set.
    pub width: i32,
}

/// A list of the library as the session file has it. What was searched for is read again as
/// the settings are then.
#[derive(Clone, Debug, PartialEq)]
pub struct KeptList {
    pub scope: Scope,
    pub subfolders: Subfolders,
    pub kind: KindFilter,
    pub orientation: Orientation,
    pub sort: SortBy,
    pub dir: Option<Dir>,
    pub query: String,
}

impl KeptList {
    fn of(scope: Scope) -> Self {
        KeptList {
            scope,
            subfolders: Subfolders::Included,
            kind: KindFilter::All,
            orientation: Orientation::All,
            sort: SortBy::Name,
            dir: None,
            query: String::new(),
        }
    }

    pub fn from_list(list: &ListOf) -> Self {
        let ListOf { scope, subfolders, kind, orientation, sort, dir, query } = list.clone();
        KeptList { scope, subfolders, kind, orientation, sort, dir, query: query.typed().to_owned() }
    }

    /// The list again. The search looks in prompts too if `prompts`.
    pub fn into_list(self, prompts: bool) -> ListOf {
        let KeptList { scope, subfolders, kind, orientation, sort, dir, query } = self;
        ListOf { scope, subfolders, kind, orientation, sort, dir, query: crate::query::Query::new(&query, prompts) }
    }

    /// Puts its lines, the first of which says where its files are. It puts none for a folder
    /// whose name cannot be on one line.
    fn put_lines(&self, put: &mut impl FnMut(&str, &str)) {
        let Some((key, value)) = scope_line(&self.scope) else { return };
        put(&format!("pane-{key}"), &value);
        if self.subfolders == Subfolders::Excluded {
            put("pane-subfolders", "0");
        }
        if self.kind != KindFilter::All {
            put("pane-kind", self.kind.key());
        }
        if self.orientation != Orientation::All {
            put("pane-orientation", self.orientation.key());
        }
        if self.sort != SortBy::Name {
            put("pane-sort", self.sort.key());
        }
        if let Some(dir) = self.dir {
            put("pane-sort-dir", dir.key());
        }
        if !self.query.is_empty() {
            put("pane-search", &self.query);
        }
    }

    /// Reads one line `put_lines` wrote after the first.
    fn read_line(&mut self, k: &str, v: &str) {
        match k {
            "pane-subfolders" if v == "0" => self.subfolders = Subfolders::Excluded,
            "pane-kind" => self.kind = KindFilter::from_key(v).unwrap_or(self.kind),
            "pane-orientation" => self.orientation = Orientation::from_key(v).unwrap_or(self.orientation),
            "pane-sort" => self.sort = SortBy::from_key(v).unwrap_or(self.sort),
            "pane-sort-dir" => self.dir = Dir::from_key(v),
            "pane-search" => self.query = v.into(),
            _ => {}
        }
    }
}

/// The line that says which list of the library `scope` is, or None for a folder whose name
/// cannot be on one line.
fn scope_line(scope: &Scope) -> Option<(&'static str, String)> {
    let named = |name: &str| Some(("scope", name.to_owned()));
    match scope {
        Scope::All => named("all"),
        Scope::Favorites => named("favorites"),
        Scope::Boards => named("boards"),
        Scope::Scenes => named("scenes"),
        Scope::Rated => named("rated"),
        Scope::Unfinished => named("unfinished"),
        Scope::Continue => named("continue"),
        Scope::Hidden => named("hidden"),
        Scope::Tag(None) => named("tags"),
        Scope::Tag(Some(name)) => Some(("scope-tag", name.clone())),
        Scope::Folder(p) => Some(("scope-folder", line_path(p)?.to_owned())),
    }
}

/// Reads a line `scope_line` gave.
fn read_scope(k: &str, v: &str) -> Option<Scope> {
    Some(match (k, v) {
        ("scope", "all") => Scope::All,
        ("scope", "favorites") => Scope::Favorites,
        ("scope", "boards") => Scope::Boards,
        ("scope", "scenes") => Scope::Scenes,
        ("scope", "rated") => Scope::Rated,
        ("scope", "unfinished") => Scope::Unfinished,
        ("scope", "continue") => Scope::Continue,
        ("scope", "hidden") => Scope::Hidden,
        ("scope", "tags") => Scope::Tag(None),
        ("scope-tag", name) => Scope::Tag(Some(name.into())),
        ("scope-folder", p) => Scope::Folder(PathBuf::from(p)),
        _ => return None,
    })
}

/// What a pane showed when rosier was closed.
#[derive(Clone, Debug, PartialEq)]
pub struct PaneState {
    pub source: PaneSource,
    /// The file on screen.
    pub file: Option<PathBuf>,
    /// Whether it was opened from the library. The pane then goes through what
    /// the library lists, in its order, instead of `source`'s files.
    pub listed: bool,
    /// That list. None in the session of an older version, for the one the library shows.
    pub list: Option<KeptList>,
    pub preferences: PanePreferences,
}

/// The lines of the session file that the settings window sets and the session keeps itself.
const OF_THE_SESSION: [&str; 4] = ["scheme", "fade", "crop-margins", "split-wide"];

/// A setting of `Settings` as a line of the session file. Each is here once: what is written,
/// read, merged with what another rosier wrote, and put back by its page comes from this.
pub(crate) struct Line {
    pub key: &'static str,
    /// The page that puts it back as rosier comes. None for one that no page does.
    pub page: Option<Group>,
    /// What follows the key, or None as rosier comes, which is not written.
    put: fn(&Settings) -> Option<String>,
    /// Reads what follows the key. One it cannot read leaves the setting as it is.
    read: fn(&mut Settings, &str),
    /// Puts it as rosier comes.
    pub reset: fn(&mut Settings),
}

/// A setting that is on or off, written as `$on` or `$off`. Only the one that is not as rosier
/// comes is ever written; anything else read is that one.
macro_rules! flag {
    ($key:literal, $page:expr, $($f:ident).+, $on:literal, $off:literal) => {
        Line {
            key: $key,
            page: $page,
            put: |s| (s.$($f).+ != Settings::default().$($f).+).then(|| (if s.$($f).+ { $on } else { $off }).into()),
            read: |s, v| s.$($f).+ = if Settings::default().$($f).+ { v != $off } else { v == $on },
            reset: |s| s.$($f).+ = Settings::default().$($f).+,
        }
    };
}

/// A setting that is a number up to `$max`.
macro_rules! number {
    ($key:literal, $page:expr, $($f:ident).+, $max:expr) => {
        Line {
            key: $key,
            page: $page,
            put: |s| (s.$($f).+ != Settings::default().$($f).+).then(|| s.$($f).+.to_string()),
            read: |s, v| {
                if let Some(n) = v.parse().ok().filter(|&n: &u8| n <= $max) {
                    s.$($f).+ = n;
                }
            },
            reset: |s| s.$($f).+ = Settings::default().$($f).+,
        }
    };
}

/// A setting that is one of `$t`, by its key.
macro_rules! named {
    ($key:literal, $page:expr, $($f:ident).+, $t:ty) => {
        Line {
            key: $key,
            page: $page,
            put: |s| (s.$($f).+ != Settings::default().$($f).+).then(|| s.$($f).+.key().into()),
            read: |s, v| {
                if let Some(x) = <$t>::from_key(v) {
                    s.$($f).+ = x;
                }
            },
            reset: |s| s.$($f).+ = Settings::default().$($f).+,
        }
    };
}

/// Every setting of `Settings`, in the order they are written.
pub(crate) const SETTINGS: [Line; 31] = {
    use Group::*;
    [
        flag!("start", Some(General), start_in_library, "library", "last"),
        flag!("save-memory", Some(General), save_memory, "1", "0"),
        flag!("wheel", Some(Viewer), wheel_zooms, "zoom", "step"),
        flag!("hide-file-names", Some(Privacy), hide_file_names, "1", "0"),
        flag!("hide-folder-names", Some(Privacy), hide_folder_names, "1", "0"),
        named!("video-tiles", Some(Library), video_tiles, TileMotion),
        named!("book-tiles", Some(Library), book_tiles, TileMotion),
        named!("scenes", Some(Library), scenes, ScenesOf),
        flag!("raw-with-jpeg", Some(Library), raw_with_jpeg, "1", "0"),
        flag!("stack-bursts", Some(Library), stack_bursts, "1", "0"),
        flag!("search-prompts", None, search_prompts, "1", "0"),
        flag!("blur-thumbs", Some(Privacy), blur_thumbs, "1", "0"),
        number!("blur-strength", Some(Privacy), blur_strength, 100),
        flag!("own-background", Some(Privacy), own_background, "1", "0"),
        number!("lock-after", Some(Privacy), lock_after, u8::MAX),
        number!("magnifier", Some(Viewer), magnifier, 100),
        flag!("histogram", None, histogram, "1", "0"),
        flag!("sharp-photos", Some(Viewer), sharp_photos, "1", "0"),
        flag!("sharp-books", Some(Books), sharp_books, "1", "0"),
        flag!("filmstrip", Some(Viewer), filmstrip, "1", "0"),
        number!("filmstrip-size", Some(Viewer), filmstrip_size, 100),
        named!("background", Some(Privacy), background, Background),
        flag!("book-direction", Some(Books), first_book.rtl, "rtl", "ltr"),
        named!("book-view", Some(Books), first_book.view, FirstView),
        flag!("favorites", Some(Library), favorites, "1", "0"),
        flag!("stars", Some(Library), stars, "1", "0"),
        flag!("tags", Some(Library), tags, "1", "0"),
        flag!("folder-colors", Some(Library), folder_colors, "1", "0"),
        flag!("boards", Some(Library), boards, "1", "0"),
        flag!("seek-frames", Some(Viewer), seek_frames, "1", "0"),
        flag!("center-window", Some(General), center_window, "1", "0"),
    ]
};

/// The keys of all lines that the settings window sets.
fn setting_keys() -> impl Iterator<Item = &'static str> {
    OF_THE_SESSION.into_iter().chain(SETTINGS.iter().map(|l| l.key))
}

fn is_setting(key: &str) -> bool {
    setting_keys().any(|k| k == key)
}

/// The lines about the window of the boards, which one rosier at a time has.
const BOARD_KEYS: [&str; 2] = ["board", "board-side"];

/// The session `text` with the settings of `now` in the place of its own, and
/// as it is when they are the same.
///
/// It is for private mode, which keeps what was looked at out of the file but
/// not a setting changed meanwhile.
pub fn with_settings(text: &str, now: &Session) -> String {
    with_settings_of(text, &now.to_text())
}

/// The session `text` with the settings of the session `now` in the place of its own.
pub fn with_settings_of(text: &str, now: &str) -> String {
    let set = |line: &&str| line.split_once(' ').is_some_and(|(k, _)| is_setting(k));
    if now.lines().filter(set).eq(text.lines().filter(set)) {
        return text.to_string();
    }
    now.lines().filter(set).chain(text.lines().filter(|l| !set(l))).flat_map(|l| [l, "\n"]).collect()
}

/// The session `now` with the settings, and where its boards were, that another rosier wrote to the
/// file since this one did. Its text is `there`, and `before` is what this one wrote last. A
/// setting changed here too is as it is here.
pub fn with_changes_of_others(now: &str, before: &str, there: &str) -> String {
    fn line<'a>(text: &'a str, key: &str) -> Option<&'a str> {
        text.lines().find(|l| l.split_once(' ').is_some_and(|(k, _)| k == key))
    }
    fn of<'a>(text: &'a str, keys: &[&str]) -> Vec<Option<&'a str>> {
        keys.iter().map(|key| line(text, key)).collect()
    }
    // Where the boards' window is and how it stands go together: one rosier's of each would
    // be a window neither had.
    let groups = setting_keys().map(|key| vec![key]).chain([BOARD_KEYS.to_vec()]);
    let theirs = |keys: &Vec<&str>| of(now, keys) == of(before, keys) && of(there, keys) != of(before, keys);
    let taken: Vec<&str> = groups.filter(theirs).flatten().collect();
    if there.is_empty() || taken.is_empty() {
        return now.to_string();
    }
    let kept = now.lines().filter(|l| l.split_once(' ').is_none_or(|(k, _)| !taken.contains(&k)));
    taken.iter().filter_map(|key| line(there, key)).chain(kept).flat_map(|l| [l, "\n"]).collect()
}

/// Writes the session to `path` whole or not at all, to a file beside it that
/// is then moved over it.
///
/// When it was written in place, rosier ended halfway (killed, the power cut)
/// left a short file, and the settings past the cut went back to their
/// defaults.
pub fn write(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        // A test's window closes after its folder was removed, and saving
        // made the folder again: 200 of them were left by each run.
        #[cfg(test)]
        if dir.parent().is_some_and(|d| !d.exists()) {
            return Ok(());
        }
        std::fs::create_dir_all(dir)?;
    }
    // For this user alone: it names the files last opened.
    rosier_media::files::write_whole(path, text.as_bytes(), true)
}

/// The main window of a `window` line, and with None for one it cannot read.
fn window_of(v: &str) -> Option<WindowPlace> {
    let words: Vec<&str> = v.split(' ').collect();
    let n: Vec<i32> = words.iter().take(5).filter_map(|n| n.parse().ok()).collect();
    match n[..] {
        [x, y, w, h, maximized] if w > 0 && h > 0 => Some(WindowPlace {
            at: [x, y, w, h],
            maximized: maximized == 1,
            screen: words.get(5).map(|s| s.to_string()),
        }),
        _ => None,
    }
}

/// Where the main window was, as rosier starts, from the session's text, unless the settings
/// center it. It is read before all else of the session.
pub fn last_window(text: &str) -> Option<WindowPlace> {
    let line = |key: &str| text.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix(' '));
    if line("center-window") == Some("1") {
        return None;
    }
    window_of(line("window")?)
}

/// Where the session is kept: beside the library database.
pub fn file(db_path: &Path) -> PathBuf {
    db_path.with_file_name("session")
}

/// A path as one line. None when it cannot be (not UTF-8, or holding a line
/// break), and that setting is then not remembered.
fn line_path(p: &Path) -> Option<&str> {
    p.to_str().filter(|s| !s.contains(['\n', '\r']))
}

/// Puts each setting that is not as it usually is.
fn put_settings(s: &Settings, put: &mut impl FnMut(&str, &str)) {
    for line in &SETTINGS {
        if let Some(value) = (line.put)(s) {
            put(line.key, &value);
        }
    }
}

impl Session {
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        let mut put = |k: &str, v: &str| {
            out.push_str(k);
            out.push(' ');
            out.push_str(v);
            out.push('\n');
        };
        if let Some((key, value)) = scope_line(&self.scope) {
            put(key, &value);
        }
        put("kind", self.kind.key());
        if self.orientation != Orientation::All {
            put("orientation", self.orientation.key());
        }
        put("sort", self.sort.key());
        if let Some(dir) = self.sort_dir {
            put("sort-dir", dir.key());
        }
        put("tile", &self.tile_size.round().to_string());
        if self.justified {
            put("justified", "1");
        }
        put("sidebar", if self.sidebar { "1" } else { "0" });
        if let Some(light) = self.light {
            put("scheme", if light { "light" } else { "dark" });
        }
        put("sidebar-width", &self.sidebar_w.round().to_string());
        put("fade", if self.fade { "1" } else { "0" });
        if self.sync_view {
            put("sync-view", "1");
        }
        if self.sync_settings {
            put("sync-settings", "1");
        }
        if self.crop_margins {
            put("crop-margins", "1");
        }
        if self.split_wide {
            put("split-wide", "1");
        }
        put_settings(&self.settings, &mut put);
        put("split", &self.split.to_string());
        put("side", if self.split_side { "1" } else { "0" });
        put("player", if self.in_player { "1" } else { "0" });
        if let Some(WindowPlace { at: [x, y, w, h], maximized, screen }) = &self.window {
            let screen = screen.as_deref().filter(|s| !s.contains(char::is_whitespace)).map(|s| format!(" {s}"));
            put("window", &format!("{x} {y} {w} {h} {}{}", u8::from(*maximized), screen.unwrap_or_default()));
        }
        if let Some([x, y, w, h]) = self.board {
            put("board", &format!("{x} {y} {w} {h}"));
        }
        if self.board_side != BoardSide::default() {
            let BoardSide { apart, open, width } = self.board_side;
            put("board-side", &format!("{} {} {width}", u8::from(apart), u8::from(open)));
        }
        put("focused", &self.focused.to_string());
        for p in &self.panes {
            match p {
                Some(p) => p.put_lines(&mut put),
                None => put("pane", "empty"),
            }
        }
        out
    }

    /// Reads what `to_text` wrote. Settings it cannot read keep `base`'s.
    pub fn parse(text: &str, base: Session) -> Session {
        let mut s = base;
        s.panes.clear();
        for line in text.lines() {
            let Some((k, v)) = line.split_once(' ') else { continue };
            if let Some(setting) = SETTINGS.iter().find(|l| l.key == k) {
                (setting.read)(&mut s.settings, v);
                continue;
            }
            match (k, v) {
                ("scope" | "scope-tag" | "scope-folder", v) => s.scope = read_scope(k, v).unwrap_or(s.scope),
                ("kind", kind) => s.kind = KindFilter::from_key(kind).unwrap_or(s.kind),
                ("orientation", shape) => s.orientation = Orientation::from_key(shape).unwrap_or(s.orientation),
                ("sort", v) => s.sort = SortBy::from_key(v).unwrap_or(s.sort),
                ("sort-dir", v) => s.sort_dir = Dir::from_key(v).or(s.sort_dir),
                ("tile", v) => s.tile_size = v.parse().unwrap_or(s.tile_size),
                ("justified", v) => s.justified = v == "1",
                ("sidebar", v) => s.sidebar = v == "1",
                ("scheme", "light") => s.light = Some(true),
                ("scheme", "dark") => s.light = Some(false),
                ("sidebar-width", v) => s.sidebar_w = v.parse().unwrap_or(s.sidebar_w),
                ("fade", v) => s.fade = v == "1",
                ("sync-view", v) => s.sync_view = v == "1",
                ("sync-settings", v) => s.sync_settings = v == "1",
                ("crop-margins", v) => s.crop_margins = v == "1",
                ("split-wide", v) => s.split_wide = v == "1",
                ("split", v) => s.split = v.parse().ok().filter(|n| [1, 2, 4].contains(n)).unwrap_or(s.split),
                ("side", v) => s.split_side = v == "1",
                ("player", v) => s.in_player = v == "1",
                ("window", v) => s.window = window_of(v),
                ("board", v) => {
                    let at: Vec<i32> = v.split(' ').filter_map(|n| n.parse().ok()).collect();
                    s.board = at.try_into().ok();
                }
                ("board-side", v) => {
                    let n: Vec<i32> = v.split(' ').filter_map(|n| n.parse().ok()).collect();
                    if let [apart, open, width] = n[..] {
                        s.board_side = BoardSide { apart: apart == 1, open: open == 1, width: width.max(0) };
                    }
                }
                ("focused", v) => s.focused = v.parse().unwrap_or(0),
                ("pane", "favorites") => s.panes.push(Some(PaneState::new(PaneSource::Favorites))),
                ("pane", "empty") => s.panes.push(None),
                ("pane-folder", p) => s.panes.push(Some(PaneState::new(PaneSource::Folder(PathBuf::from(p))))),
                (k, v) => {
                    if let Some(p) = s.panes.last_mut().and_then(Option::as_mut) {
                        p.read_line(k, v);
                    }
                }
            }
        }
        // Sessions from before sorts had a direction: date, size and date
        // taken ran newest and largest first.
        if s.sort != SortBy::Name && s.sort_dir.is_none() {
            s.sort_dir = Some(Dir::Desc);
        }
        s.panes.truncate(s.split);
        s.focused = s.focused.min(s.split - 1);
        s
    }

    pub fn load(path: &Path, base: Session) -> Option<Session> {
        std::fs::read_to_string(path).ok().map(|t| Session::parse(&t, base))
    }
}

impl PaneState {
    fn new(source: PaneSource) -> Self {
        PaneState { source, file: None, listed: false, list: None, preferences: PanePreferences::default() }
    }

    /// Puts the lines of this pane. They start with its source, and those after
    /// it belong to it.
    fn put_lines(&self, put: &mut impl FnMut(&str, &str)) {
        match &self.source {
            PaneSource::Favorites => put("pane", "favorites"),
            PaneSource::Folder(dir) => match line_path(dir) {
                Some(dir) => put("pane-folder", dir),
                None => return put("pane", "empty"),
            },
        }
        if let Some(f) = self.file.as_deref().and_then(line_path) {
            put("file", f);
        }
        if self.listed {
            put("listed", "1");
        }
        if let Some(list) = self.list.as_ref().filter(|_| self.listed) {
            list.put_lines(put);
        }
        let p = &self.preferences;
        // Each order on a line of its own, as older versions read them.
        put("shuffle", if p.order == PlayOrder::Shuffle { "1" } else { "0" });
        match p.order {
            PlayOrder::RepeatOne => put("repeat-one", "1"),
            PlayOrder::InOrder => put("stop-at-end", "1"),
            PlayOrder::Shuffle | PlayOrder::Loop => {}
        }
        if p.muted {
            put("muted", "1");
        }
        if p.fit != Fit::Contain {
            put("fit", p.fit.key());
        }
        if p.lock_view {
            put("lock-view", "1");
        }
        put("interval", &p.interval.as_secs().to_string());
        put("volume", &format!("{:.0}", p.volume));
        put("speed", &p.speed.to_string());
    }

    /// Reads one line `put_lines` wrote after the source.
    fn read_line(&mut self, k: &str, v: &str) {
        let preferences = &mut self.preferences;
        match k {
            "file" => self.file = Some(PathBuf::from(v)),
            "listed" => self.listed = v == "1",
            _ if k.starts_with("pane-") => {
                if let Some(scope) = k.strip_prefix("pane-").and_then(|k| read_scope(k, v)) {
                    self.list = Some(KeptList::of(scope));
                } else if let Some(list) = &mut self.list {
                    list.read_line(k, v);
                }
            }
            "muted" => preferences.muted = v == "1",
            "fit" => preferences.fit = Fit::from_key(v).unwrap_or(preferences.fit),
            "lock-view" => preferences.lock_view = v == "1",
            // Older versions wrote more than one of these, of which the first counts.
            "shuffle" if v == "1" => preferences.order = PlayOrder::Shuffle,
            "repeat-one" if v == "1" && preferences.order == PlayOrder::Loop => {
                preferences.order = PlayOrder::RepeatOne;
            }
            "stop-at-end" if v == "1" && preferences.order == PlayOrder::Loop => preferences.order = PlayOrder::InOrder,
            "interval" => preferences.interval = v.parse().map_or(preferences.interval, clamp_interval),
            "volume" => preferences.volume = v.parse().map_or(preferences.volume, |v: f64| v.clamp(0.0, MAX_VOLUME)),
            "speed" => preferences.speed = v.parse().map_or(preferences.speed, |v: f64| v.clamp(0.25, 4.0)),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use rosier_media::book::FirstBook;

    fn base() -> Session {
        Session {
            scope: Scope::All,
            kind: KindFilter::All,
            orientation: Orientation::All,
            sort: SortBy::Name,
            sort_dir: None,
            tile_size: 180.0,
            justified: false,
            sidebar: true,
            light: None,
            sidebar_w: 240.0,
            fade: true,
            sync_view: false,
            sync_settings: false,
            crop_margins: false,
            split_wide: false,
            settings: Settings::default(),
            split: 1,
            split_side: false,
            in_player: false,
            board: None,
            board_side: BoardSide::default(),
            window: None,
            focused: 0,
            panes: Vec::new(),
        }
    }

    #[test]
    fn fresh_panes_and_sessions_share_defaults() {
        let mut pane = crate::pane::Pane::empty();
        let state = PaneState::new(PaneSource::Favorites);
        assert_eq!(pane.preferences(), state.preferences);
        let parsed = Session::parse("pane favorites\n", base());
        assert_eq!(parsed.panes[0].as_ref().unwrap().preferences, pane.preferences());
        let preferences = PanePreferences {
            order: PlayOrder::Shuffle,
            lock_view: true,
            fit: Fit::Actual,
            muted: true,
            interval: Duration::from_secs(13),
            volume: 23.0,
            speed: 1.75,
        };
        for paused in [false, true] {
            pane.state_mut().play.paused = paused;
            pane.restore_preferences(preferences);
            assert_eq!(pane.preferences(), preferences);
            assert_eq!(pane.play.paused, paused, "restoration decides pause separately");
        }
    }

    #[test]
    fn pane_preferences_keep_the_session_text_format() {
        let s = Session { panes: vec![Some(PaneState::new(PaneSource::Favorites))], ..base() };
        assert!(s.to_text().ends_with("pane favorites\nshuffle 0\ninterval 5\nvolume 80\nspeed 1\n"));
    }

    /// Settings of which none is as rosier comes.
    fn all_changed() -> Settings {
        Settings {
            start_in_library: true,
            save_memory: true,
            wheel_zooms: true,
            video_tiles: TileMotion::Never,
            book_tiles: TileMotion::All,
            scenes: ScenesOf::Watched,
            sharp_photos: true,
            sharp_books: true,
            raw_with_jpeg: false,
            stack_bursts: false,
            search_prompts: true,
            blur_thumbs: true,
            blur_strength: 80,
            hide_file_names: true,
            hide_folder_names: true,
            own_background: true,
            lock_after: 10,
            magnifier: 90,
            histogram: false,
            filmstrip: false,
            filmstrip_size: 20,
            background: Background::Mist,
            first_book: FirstBook { rtl: false, view: FirstView::Vertical },
            favorites: false,
            stars: false,
            tags: false,
            folder_colors: false,
            boards: false,
            seek_frames: false,
            center_window: true,
        }
    }

    /// Where the boards' window is and how it stands are one rosier's or the other's, never one
    /// of each.
    #[test]
    fn the_window_of_the_boards_is_merged_whole() {
        let before = "board 0 0 300 200\nboard-side 1 1 300\n";
        let now = "board 10 10 300 200\nboard-side 1 1 300\n";
        let there = "board 0 0 300 200\nboard-side 0 1 300\n";
        assert_eq!(with_changes_of_others(now, before, there), now);
        assert_eq!(with_changes_of_others(before, before, there), there);
    }

    /// Every setting has a line of its own, which puts it back as rosier comes.
    #[test]
    fn each_setting_has_one_line() {
        let mut s = all_changed();
        SETTINGS.iter().for_each(|l| (l.reset)(&mut s));
        assert_eq!(s, Settings::default());
        let keys: std::collections::HashSet<&str> = setting_keys().collect();
        assert_eq!(keys.len(), OF_THE_SESSION.len() + SETTINGS.len());
        assert!(SETTINGS.iter().all(|l| (l.put)(&all_changed()).is_some()), "each is written");
    }

    /// The window comes back where it was, unless the settings center it or the line is not one.
    #[test]
    fn the_window_is_read_first() {
        let place = |screen: Option<&str>| WindowPlace {
            at: [10, -20, 1500, 900],
            maximized: true,
            screen: screen.map(str::to_string),
        };
        assert_eq!(last_window("scope all\nwindow 10 -20 1500 900 1\n"), Some(place(None)));
        assert_eq!(last_window("window 10 -20 1500 900 1 3f2a\n"), Some(place(Some("3f2a"))));
        assert_eq!(last_window("window 10 20 1500 900 0\ncenter-window 1\n"), None);
        assert_eq!(last_window("window 10 20 0 900 0\n"), None);
        assert_eq!(last_window("window-x 1\n"), None);
    }

    #[test]
    fn round_trips_through_text() {
        let s = Session {
            scope: Scope::Folder("/pics/trip 2026".into()),
            kind: KindFilter::Videos,
            orientation: Orientation::Tall,
            sort: SortBy::Date,
            sort_dir: Some(Dir::Asc),
            tile_size: 240.0,
            justified: true,
            sidebar: false,
            light: Some(true),
            sidebar_w: 320.0,
            fade: false,
            sync_view: true,
            sync_settings: true,
            crop_margins: true,
            split_wide: true,
            settings: all_changed(),
            split: 2,
            split_side: true,
            in_player: true,
            window: Some(WindowPlace { at: [-20, 30, 1500, 900], maximized: true, screen: Some("9b1e-44".into()) }),
            board: Some([-40, 60, 900, 680]),
            board_side: BoardSide { apart: true, open: false, width: 512 },
            focused: 1,
            panes: vec![
                Some(PaneState {
                    source: PaneSource::Folder("/pics/trip 2026".into()),
                    file: Some("/pics/trip 2026/a b.jpg".into()),
                    listed: true,
                    list: Some(KeptList {
                        kind: KindFilter::Photos,
                        orientation: Orientation::Wide,
                        sort: SortBy::Taken,
                        dir: Some(Dir::Asc),
                        query: "fox -red".into(),
                        ..KeptList::of(Scope::Tag(Some("trip to Rome".into())))
                    }),
                    preferences: PanePreferences {
                        order: PlayOrder::Shuffle,
                        lock_view: true,
                        fit: Fit::Cover,
                        muted: true,
                        interval: Duration::from_secs(9),
                        volume: 35.0,
                        speed: 1.5,
                    },
                }),
                Some(PaneState { file: Some("/pics/x.mp4".into()), ..PaneState::new(PaneSource::Favorites) }),
            ],
        };
        assert_eq!(Session::parse(&s.to_text(), base()), s);
    }

    /// A session from before the settings window has none of its lines, and
    /// lines it cannot read leave the usual.
    #[test]
    fn settings_missing_or_broken_are_the_usual() {
        assert_eq!(Session::parse("fade 0\nsplit 2\n", base()).settings, Settings::default());
        let text = "start\nstart somewhere\nwheel 3\nvideo-tiles maybe\nbook-tiles 7\nsearch-prompts yes\n\
                    blur-thumbs on\nblur-strength 101\nbackground gold\nown-background yes\nmagnifier big\nlock-after soon\nfilmstrip-size -1\n\
                    book-direction up\nbook-view four\n";
        assert_eq!(Session::parse(text, base()).settings, Settings::default());
        assert!(!base().to_text().contains("start"), "the usual is not written");
    }

    /// Every line the settings window sets is taken over, and nothing else.
    #[test]
    fn a_session_takes_the_settings_of_another() {
        let before = "scope all\nscheme dark\nfade 1\nplayer 0\npane-folder /seen\ninterval 7\n";
        let settings = Settings { first_book: FirstBook { rtl: false, view: FirstView::Single }, ..all_changed() };
        let now = Session {
            scope: Scope::Folder("/secret".into()),
            light: Some(true),
            fade: false,
            crop_margins: true,
            split_wide: true,
            settings,
            panes: vec![Some(PaneState::new(PaneSource::Folder("/secret".into())))],
            ..base()
        };
        let text = with_settings(before, &now);
        assert!(!text.contains("secret") && !text.contains("dark"), "{text}");
        let kept = Session::parse(&text, base());
        assert_eq!((kept.settings, kept.light, kept.fade), (settings, Some(true), false));
        assert!(kept.crop_margins && kept.split_wide);
        let pane = kept.panes[0].as_ref().unwrap();
        assert_eq!((&pane.source, pane.preferences.interval.as_secs()), (&PaneSource::Folder("/seen".into()), 7));
        assert_eq!(with_settings(&text, &now), text, "the same again");
    }

    #[test]
    fn every_scope_filter_and_sort_comes_back() {
        for scope in [
            Scope::All,
            Scope::Favorites,
            Scope::Boards,
            Scope::Scenes,
            Scope::Unfinished,
            Scope::Rated,
            Scope::Continue,
            Scope::Hidden,
            Scope::Tag(None),
            Scope::Tag(Some("to print".into())),
        ] {
            for (kind, sort, sort_dir) in [
                (KindFilter::All, SortBy::Name, None),
                (KindFilter::All, SortBy::Name, Some(Dir::Asc)),
                (KindFilter::Photos, SortBy::Taken, Some(Dir::Desc)),
                (KindFilter::Videos, SortBy::Size, Some(Dir::Asc)),
                (KindFilter::Books, SortBy::Name, None),
            ] {
                let s = Session { scope: scope.clone(), kind, sort, sort_dir, ..base() };
                assert_eq!(Session::parse(&s.to_text(), base()), s);
            }
        }
    }

    /// What the text says wins over the settings it is read on top of, also
    /// where it says the usual.
    #[test]
    fn the_usual_settings_are_read_over_others() {
        let other = Session {
            scope: Scope::Rated,
            kind: KindFilter::Books,
            sort: SortBy::Size,
            sort_dir: Some(Dir::Asc),
            light: Some(true),
            ..base()
        };
        let s = Session::parse("scope all\nkind all\nsort name\nsort-dir desc\nscheme dark\n", other);
        assert_eq!((s.scope, s.kind, s.sort), (Scope::All, KindFilter::All, SortBy::Name));
        assert_eq!((s.sort_dir, s.light), (Some(Dir::Desc), Some(false)));
    }

    #[test]
    fn the_play_order_comes_back() {
        let read = |line: &str| {
            let s = Session::parse(&format!("pane favorites\n{line}\n"), base());
            let p = s.panes[0].as_ref().unwrap().preferences;
            p.order
        };
        assert_eq!(read("repeat-one 1"), PlayOrder::RepeatOne);
        assert_eq!(read("stop-at-end 1"), PlayOrder::InOrder);
        assert_eq!(read("repeat-one 0\nstop-at-end 0"), PlayOrder::Loop);
        assert_eq!(read("shuffle 1\nstop-at-end 1"), PlayOrder::Shuffle);
        assert_eq!(read("shuffle 0\nrepeat-one 1\nstop-at-end 1"), PlayOrder::RepeatOne);
    }

    #[test]
    fn a_sort_saved_without_a_direction_runs_as_before() {
        let s = Session::parse("sort size\n", base());
        assert_eq!((s.sort, s.sort_dir), (SortBy::Size, Some(Dir::Desc)));
        let s = Session::parse("sort name\n", base());
        assert_eq!((s.sort, s.sort_dir), (SortBy::Name, None));
    }

    #[test]
    fn pane_settings_before_any_pane_are_ignored() {
        let text = "file /a.jpg\nmuted 1\nfit cover\nlock-view 1\nshuffle 1\ninterval 9\nvolume 5\nspeed 2\n\
                    split 2\npane empty\nmuted 1\npane favorites\n";
        let s = Session::parse(text, base());
        assert_eq!(s.panes, vec![None, Some(PaneState::new(PaneSource::Favorites))]);
    }

    #[test]
    fn broken_lines_keep_the_defaults() {
        let text = "tile wide\nsplit 3\nkind music\nfile /orphan.jpg\nvolume 400\nfocused 9\nnonsense\n\
                    pane-folder /a\nvolume 400\nspeed 99\ninterval 0\n";
        let s = Session::parse(text, base());
        assert_eq!((s.tile_size, s.split, s.kind), (180.0, 1, KindFilter::All));
        assert_eq!(s.focused, 0, "within the panes");
        assert_eq!(s.panes.len(), 1);
        let p = s.panes[0].as_ref().unwrap();
        assert_eq!(
            (p.file.as_ref(), p.preferences.volume, p.preferences.speed, p.preferences.interval.as_secs()),
            (None, MAX_VOLUME, 4.0, 1)
        );
    }

    #[test]
    fn paths_that_cannot_be_a_line_are_left_out() {
        let mut s = base();
        s.scope = Scope::Folder("/a\nb".into());
        s.split = 2;
        s.panes =
            vec![Some(PaneState::new(PaneSource::Folder("/x\ny".into()))), Some(PaneState::new(PaneSource::Favorites))];
        let text = s.to_text();
        assert!(!text.contains("/a"));
        let back = Session::parse(&text, base());
        assert_eq!(back.scope, Scope::All);
        assert_eq!(back.panes[0], None, "the unwritable pane is empty");
        assert_eq!(back.panes[1].as_ref().unwrap().source, PaneSource::Favorites, "the next stays in its place");
    }

    #[test]
    fn a_session_is_written_whole_with_no_file_left_beside_it() {
        let dir = rosier_media::test_dir::TempDir::new("session-write");
        let path = dir.join("session");
        super::write(&path, "scope all\n").unwrap();
        super::write(&path, "scope favorites\n").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "scope favorites\n");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1, "nothing beside it");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        // Another rosier's file being written is left alone.
        let other = path.with_extension("tmp");
        std::fs::write(&other, "sco").unwrap();
        super::write(&path, "scope all\n").unwrap();
        assert_eq!(std::fs::read_to_string(&other).unwrap(), "sco");
        // One that cannot be written leaves the last one whole.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let mode = |m| std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(m)).unwrap();
            mode(0o500);
            let written = super::write(&path, "scope favorites\n");
            mode(0o700);
            // Root writes anywhere.
            if written.is_err() {
                assert_eq!(std::fs::read_to_string(&path).unwrap(), "scope all\n");
            }
        }
    }
}
