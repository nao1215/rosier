//! What rosier remembers between runs, which is how the library was shown and
//! what each pane was showing, and what the settings window sets.
//!
//! It is kept as a small text file beside the database, one "key value" per
//! line, so an unknown or broken line costs only that setting.

use std::path::{Path, PathBuf};

use crate::library::PaneSource;
use crate::library::{Dir, KindFilter, ListOf, Orientation, Scope, SortBy, Subfolders};
use crate::prefs::{Background, Fit, PanePreferences, PlayOrder, ScenesOf, Settings, TileMotion, clamp_interval};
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
    /// Where the board's window is, when it is open.
    pub board: Option<[i32; 4]>,
    pub board_side: BoardSide,
    pub focused: usize,
    /// One per pane; None for a pane showing nothing.
    pub panes: Vec<Option<PaneState>>,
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

/// The lines of the session file that the settings window sets.
const SETTINGS_KEYS: [&str; 28] = [
    "scheme",
    "fade",
    "crop-margins",
    "split-wide",
    "start",
    "save-memory",
    "wheel",
    "video-tiles",
    "book-tiles",
    "scenes",
    "raw-with-jpeg",
    "stack-bursts",
    "search-prompts",
    "blur-thumbs",
    "blur-strength",
    "hide-file-names",
    "hide-folder-names",
    "background",
    "own-background",
    "lock-after",
    "magnifier",
    "histogram",
    "filmstrip",
    "filmstrip-size",
    "sharp-photos",
    "sharp-books",
    "book-direction",
    "book-view",
];

/// The lines about the window of the boards, which one rosier at a time has.
const BOARD_KEYS: [&str; 2] = ["board", "board-side"];

/// The session `text` with the settings of `now` in the place of its own, and
/// as it is when they are the same.
///
/// It is for private mode, which keeps what was looked at out of the file but
/// not a setting changed meanwhile.
pub fn with_settings(text: &str, now: &Session) -> String {
    let set = |line: &&str| line.split_once(' ').is_some_and(|(k, _)| SETTINGS_KEYS.contains(&k));
    let now = now.to_text();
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
    let theirs = |key: &&str| line(now, key) == line(before, key) && line(there, key) != line(before, key);
    let taken: Vec<&str> = SETTINGS_KEYS.into_iter().chain(BOARD_KEYS).filter(theirs).collect();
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
    let usual = Settings::default();
    if s.start_in_library {
        put("start", "library");
    }
    if s.save_memory {
        put("save-memory", "1");
    }
    if s.wheel_zooms {
        put("wheel", "zoom");
    }
    if s.hide_file_names {
        put("hide-file-names", "1");
    }
    if s.hide_folder_names {
        put("hide-folder-names", "1");
    }
    if s.video_tiles != usual.video_tiles {
        put("video-tiles", s.video_tiles.key());
    }
    if s.book_tiles != usual.book_tiles {
        put("book-tiles", s.book_tiles.key());
    }
    if s.scenes != ScenesOf::None {
        put("scenes", s.scenes.key());
    }
    if !s.raw_with_jpeg {
        put("raw-with-jpeg", "0");
    }
    if !s.stack_bursts {
        put("stack-bursts", "0");
    }
    if s.search_prompts {
        put("search-prompts", "1");
    }
    if s.blur_thumbs {
        put("blur-thumbs", "1");
    }
    if s.blur_strength != usual.blur_strength {
        put("blur-strength", &s.blur_strength.to_string());
    }
    if s.own_background {
        put("own-background", "1");
    }
    if s.lock_after != 0 {
        put("lock-after", &s.lock_after.to_string());
    }
    if s.magnifier != usual.magnifier {
        put("magnifier", &s.magnifier.to_string());
    }
    if !s.histogram {
        put("histogram", "0");
    }
    if s.sharp_photos {
        put("sharp-photos", "1");
    }
    if s.sharp_books {
        put("sharp-books", "1");
    }
    if !s.filmstrip {
        put("filmstrip", "0");
    }
    if s.filmstrip_size != usual.filmstrip_size {
        put("filmstrip-size", &s.filmstrip_size.to_string());
    }
    if s.background != usual.background {
        put("background", s.background.key());
    }
    if !s.first_book.rtl {
        put("book-direction", "ltr");
    }
    if s.first_book.view != usual.first_book.view {
        put("book-view", s.first_book.view.key());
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
                ("start", v) => s.settings.start_in_library = v == "library",
                ("save-memory", v) => s.settings.save_memory = v == "1",
                ("hide-file-names", v) => s.settings.hide_file_names = v == "1",
                ("hide-folder-names", v) => s.settings.hide_folder_names = v == "1",
                ("wheel", v) => s.settings.wheel_zooms = v == "zoom",
                ("video-tiles", v) => {
                    s.settings.video_tiles = TileMotion::from_key(v).unwrap_or(s.settings.video_tiles);
                }
                ("book-tiles", v) => {
                    s.settings.book_tiles = TileMotion::from_key(v).unwrap_or(s.settings.book_tiles);
                }
                ("scenes", v) => s.settings.scenes = ScenesOf::from_key(v).unwrap_or(s.settings.scenes),
                ("raw-with-jpeg", v) => s.settings.raw_with_jpeg = v != "0",
                ("stack-bursts", v) => s.settings.stack_bursts = v != "0",
                ("search-prompts", v) => s.settings.search_prompts = v == "1",
                ("blur-thumbs", v) => s.settings.blur_thumbs = v == "1",
                ("blur-strength", v) => {
                    if let Some(strength) = v.parse().ok().filter(|&n| n <= 100) {
                        s.settings.blur_strength = strength;
                    }
                }
                ("own-background", v) => s.settings.own_background = v == "1",
                ("lock-after", v) => s.settings.lock_after = v.parse().unwrap_or(0),
                ("histogram", v) => s.settings.histogram = v != "0",
                ("sharp-photos", v) => s.settings.sharp_photos = v == "1",
                ("sharp-books", v) => s.settings.sharp_books = v == "1",
                ("filmstrip", v) => s.settings.filmstrip = v != "0",
                ("filmstrip-size", v) => {
                    if let Some(size) = v.parse().ok().filter(|&n| n <= 100) {
                        s.settings.filmstrip_size = size;
                    }
                }
                ("magnifier", v) => {
                    if let Some(size) = v.parse().ok().filter(|&n| n <= 100) {
                        s.settings.magnifier = size;
                    }
                }
                ("background", v) => {
                    if let Some(b) = Background::from_key(v) {
                        s.settings.background = b;
                    }
                }
                ("book-direction", v) => s.settings.first_book.rtl = v != "ltr",
                ("book-view", v) => {
                    s.settings.first_book.view = FirstView::from_key(v).unwrap_or(s.settings.first_book.view);
                }
                ("split", v) => s.split = v.parse().ok().filter(|n| [1, 2, 4].contains(n)).unwrap_or(s.split),
                ("side", v) => s.split_side = v == "1",
                ("player", v) => s.in_player = v == "1",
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
            settings: Settings {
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
            },
            split: 2,
            split_side: true,
            in_player: true,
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
        let settings = Settings {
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
            first_book: FirstBook { rtl: false, view: FirstView::Single },
        };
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
