//! rosier: a fast viewer for large picture and video libraries.

mod assets;
#[cfg(feature = "devtools")]
mod bench;
mod db;
mod desktop;
mod glass;
mod grid;
mod i18n;
mod media;
mod mpv;
mod pane;
mod pip;
mod theme;
mod thumb;
mod thumbpool;
mod turbo;
mod ui;
mod ui_browse;
mod ui_help;
mod ui_onboard;
mod ui_split;
mod video;

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{
    App, Application, Bounds, Context, FocusHandle, KeyDownEvent, ListAlignment, ListOffset, ListState,
    PathPromptOptions, RenderImage, TitlebarOptions, Window, WindowBounds, WindowOptions, div, prelude::*, px, size,
};

use media::{Entry, Kind};
use pane::{Pane, PaneSource, Rng};
use turbo::Bgra;
use video::{Msg, Video};

// Many threads decode images at once; glibc's per-thread arenas kept ~1 GB
// after a cold scroll through big PNGs. mimalloc hands memory back.
#[global_allocator]
static GLOBAL: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// Player controls fade out after this long without pointer movement.
pub(crate) const CONTROLS_IDLE: Duration = Duration::from_millis(2500);

/// Memory budget for decoded thumbnails held for the grid.
const THUMB_BUDGET_BYTES: usize = 320 << 20;

pub(crate) fn to_render_image(b: Bgra) -> Option<Arc<RenderImage>> {
    let buf = image::RgbaImage::from_raw(b.width, b.height, b.pixels)?;
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(buf)])))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Screen {
    /// First run: pick the folders.
    Onboarding,
    Browse,
    Split,
}

/// What part of the library the grid shows.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Scope {
    All,
    Favorites,
    /// A source or a folder inside one (includes subfolders).
    Folder(PathBuf),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum KindFilter {
    All,
    Photos,
    Videos,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SortBy {
    Name,
    Date,
    Size,
}

/// Sidebar entry for a folder directly under a source.
pub(crate) struct SideFolder {
    pub name: String,
    pub path: PathBuf,
    pub count: usize,
}

pub(crate) struct Rosier {
    db_path: PathBuf,
    sources: Vec<db::Source>,
    /// Files per source and the folders right under it, for the sidebar.
    source_counts: Vec<usize>,
    side_folders: Vec<Vec<SideFolder>>,
    collapsed: HashSet<i64>,
    /// True once the index has been read the first time.
    loaded: bool,
    /// True while sources are being rescanned.
    indexing: bool,
    /// Folders picked during onboarding, not yet added.
    pending_sources: Vec<PathBuf>,
    entries: Arc<Vec<Entry>>,
    id_index: HashMap<i64, usize>,
    /// Bumped when `entries` is replaced; late thumbnail results are dropped.
    epoch: u64,
    favorites: Vec<i64>,
    favorite_set: HashSet<i64>,
    /// Folders hidden from the library (and their subfolders).
    excluded: Vec<PathBuf>,
    sync_note: Option<String>,

    screen: Screen,
    // Browse.
    scope: Scope,
    kind: KindFilter,
    sort: SortBy,
    /// Target tile width in logical pixels (toolbar slider).
    tile_size: f32,
    /// Entry indices the grid shows, in display order.
    shown: Vec<usize>,
    rows: grid::Layout,
    /// Set when `rows` must be rebuilt (filters, entries or columns changed).
    rows_dirty: bool,
    rows_cols: usize,
    list: ListState,
    selected: Option<usize>,
    /// Keep this tile in view after the tile size changes.
    reveal_after_resize: Option<usize>,
    /// Tile resize keeps this entry under the pointer: (entry, where in the
    /// tile the pointer was as a fraction of its height, pointer y in the list).
    resize_anchor: Option<(usize, f32, f32)>,
    /// Dragging the grid's scrollbar: where on the thumb it was grabbed.
    pub(crate) scroll_drag: Option<f32>,
    cols: usize,
    cell_w: f32,
    grid_h: f32,
    /// Whether the shortcut sheet (?) is open.
    show_help: bool,
    /// Whether the library sidebar is shown (Ctrl+B).
    sidebar_visible: bool,
    /// Split pane waiting for the user to pick something in the grid.
    picking_for: Option<usize>,

    // Thumbnails.
    thumbs: HashMap<usize, Arc<RenderImage>>,
    order: VecDeque<usize>,
    failed: HashSet<usize>,
    /// Tiles drawn this frame that still need a thumbnail, nearest first.
    wanted: VecDeque<usize>,
    visible: HashSet<usize>,
    pool: thumbpool::Pool,
    /// Thumbnails still being made for what is on screen (status bar).
    pending: usize,
    /// Square thumbnail size in pixels; grows with the tile size and the
    /// screen's scale factor.
    thumb_side: u32,
    from_cache: usize,
    generated: usize,

    // Window, onboarding and split view.
    /// Onboarding: add rosier to the app menu when done.
    pub(crate) register_app: bool,
    /// Height of rosier's own title bar: 0 unless the desktop leaves window
    /// decorations to the app (GNOME on Wayland).
    pub(crate) titlebar_h: f32,
    /// The language list in the sidebar is open.
    lang_menu: bool,
    /// The main window, so PiP can bring it forward.
    main_window: Option<gpui::AnyWindowHandle>,
    /// The picture-in-picture window, if one is open.
    pip: Option<gpui::WindowHandle<pip::PipView>>,
    /// Pane under the pointer and when the pointer last moved; controls
    /// and the cursor hide after CONTROLS_IDLE without movement.
    hover_pane: Option<usize>,
    pointer_moved_at: Instant,
    /// Whether controls were drawn in the last frame (for the idle timer).
    controls_shown: bool,
    split: usize,
    /// Two panes side by side instead of stacked (stacked fits wide video better).
    split_side: bool,
    panes: Vec<Pane>,
    focused: usize,
    rng: Rng,

    /// Blurred image of the selection, behind the glass panels.
    ambient: Option<Arc<RenderImage>>,
    ambient_for: Option<usize>,

    focus: FocusHandle,
}

impl Rosier {
    fn new(db_path: PathBuf, initial: Vec<PathBuf>, cx: &mut Context<Self>) -> Self {
        Self::spawn_clock(cx);
        let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
        let (pool, done) = thumbpool::Pool::start(cores.saturating_sub(4).max(2));
        cx.spawn(async move |this, cx| {
            while let Ok(d) = done.recv().await {
                if this.update(cx, |this, cx| this.on_thumb(d, cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        let mut this = Self {
            db_path,
            sources: Vec::new(),
            source_counts: Vec::new(),
            side_folders: Vec::new(),
            collapsed: HashSet::new(),
            loaded: false,
            indexing: false,
            pending_sources: Vec::new(),
            entries: Arc::new(Vec::new()),
            id_index: HashMap::new(),
            epoch: 0,
            favorites: Vec::new(),
            favorite_set: HashSet::new(),
            excluded: Vec::new(),
            sync_note: None,
            screen: Screen::Browse,
            scope: Scope::All,
            kind: KindFilter::All,
            sort: SortBy::Name,
            tile_size: theme::TILE_DEFAULT,
            shown: Vec::new(),
            rows: grid::Layout::default(),
            rows_dirty: true,
            rows_cols: 0,
            // Overdraw doubles as prefetch: rows this far past the screen are
            // laid out, so their thumbnails are requested early.
            list: ListState::new(0, ListAlignment::Top, px(1600.0)),
            selected: None,
            reveal_after_resize: None,
            resize_anchor: None,
            scroll_drag: None,
            cols: 1,
            cell_w: theme::TILE_DEFAULT,
            grid_h: 600.0,
            show_help: false,
            sidebar_visible: true,
            picking_for: None,
            thumbs: HashMap::new(),
            order: VecDeque::new(),
            failed: HashSet::new(),
            wanted: VecDeque::new(),
            visible: HashSet::new(),
            pool,
            pending: 0,
            thumb_side: thumb::SQUARE_PX,
            from_cache: 0,
            generated: 0,
            lang_menu: false,
            titlebar_h: 0.0,
            register_app: true,
            main_window: None,
            pip: None,
            hover_pane: None,
            pointer_moved_at: Instant::now(),
            controls_shown: false,
            split: 1,
            split_side: false,
            panes: vec![Pane::empty()],
            focused: 0,
            rng: Rng::seeded(),
            ambient: None,
            ambient_for: None,
            focus: cx.focus_handle(),
        };
        this.load_library(initial, cx);
        this
    }

    /// Five times a second: advance image slideshows and refresh video
    /// position/volume for the controls.
    fn spawn_clock(cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(200)).await;
                let alive = this
                    .update(cx, |this, cx| {
                        if this.screen != Screen::Split {
                            return;
                        }
                        let mut changed = false;
                        for p in &mut this.panes {
                            if let Some(v) = &p.video {
                                let (pos, dur, vol) = v.status();
                                p.time = (pos, dur);
                                p.volume = vol;
                                changed = true;
                            }
                        }
                        let due: Vec<usize> = (0..this.panes.len())
                            .filter(|&i| {
                                let p = &this.panes[i];
                                p.slideshow
                                    && !p.paused
                                    && p.video.is_none()
                                    && p.current().is_some()
                                    && p.shown_at.elapsed() >= p.interval
                            })
                            .collect();
                        for i in due {
                            this.advance(i, 1, cx);
                        }
                        if this.controls_shown && this.pointer_moved_at.elapsed() >= CONTROLS_IDLE {
                            changed = true;
                        }
                        if changed {
                            cx.notify();
                        }
                    })
                    .is_ok();
                if !alive {
                    break;
                }
            }
        })
        .detach();
    }

    // ---- Library -------------------------------------------------------

    /// Registers `add` as sources, shows the indexed files right away, then
    /// rescans every source in the background and refreshes if anything
    /// changed on disk.
    fn load_library(&mut self, add: Vec<PathBuf>, cx: &mut Context<Self>) {
        let db_path = self.db_path.clone();
        self.indexing = true;
        cx.spawn(async move |this, cx| {
            let path = db_path.clone();
            let first = cx
                .background_executor()
                .spawn(async move {
                    let conn = db::open(&path)?;
                    for p in &add {
                        db::add_source(&conn, p)?;
                    }
                    let excluded = db::excluded(&conn)?;
                    let mut items = db::present_items(&conn)?;
                    items.retain(|e| !excluded.iter().any(|x| e.path.starts_with(x)));
                    Ok::<_, anyhow::Error>((db::sources(&conn)?, items, db::favorites(&conn)?, excluded))
                })
                .await;
            let sources = match first {
                Ok((sources, items, favs, excluded)) => {
                    let s2 = sources.clone();
                    let _ = this.update(cx, |this, cx| {
                        this.sources = s2;
                        this.favorites = favs;
                        this.excluded = excluded;
                        if !this.loaded {
                            this.loaded = true;
                            if this.sources.is_empty() {
                                this.screen = Screen::Onboarding;
                            }
                        }
                        this.set_entries(items, cx);
                    });
                    sources
                }
                Err(e) => {
                    let _ = this.update(cx, |this, cx| {
                        this.loaded = true;
                        this.indexing = false;
                        this.sync_note = Some(i18n::tf("status.index_error", &[("error", format!("{e:#}"))]));
                        cx.notify();
                    });
                    return;
                }
            };
            let t = Instant::now();
            let path = db_path.clone();
            let synced = cx
                .background_executor()
                .spawn(async move {
                    let mut conn = db::open(&path)?;
                    let mut total = db::SyncStats::default();
                    for src in &sources {
                        let s = db::sync_source(&mut conn, src)?;
                        total.added += s.added;
                        total.changed += s.changed;
                        total.missing += s.missing;
                    }
                    let items = if total.is_empty() {
                        None
                    } else {
                        let excluded = db::excluded(&conn)?;
                        let mut items = db::present_items(&conn)?;
                        items.retain(|e| !excluded.iter().any(|x| e.path.starts_with(x)));
                        Some(items)
                    };
                    Ok::<_, anyhow::Error>((total, items))
                })
                .await;
            let ms = t.elapsed().as_millis();
            let _ = this.update(cx, |this, cx| {
                this.indexing = false;
                match synced {
                    Ok((total, items)) => {
                        eprintln!("scan: rescanned in {ms} ms: {total:?}");
                        if total.added + total.missing > 0 {
                            this.sync_note = Some(i18n::tf(
                                "status.rescan",
                                &[("added", total.added.to_string()), ("gone", total.missing.to_string())],
                            ));
                        }
                        if let Some(items) = items {
                            this.set_entries(items, cx);
                        }
                    }
                    Err(e) => this.sync_note = Some(i18n::tf("status.rescan_error", &[("error", format!("{e:#}"))])),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Replaces the file list. Panes keep playing the same files.
    fn set_entries(&mut self, items: Vec<Entry>, cx: &mut Context<Self>) {
        let old_current: Vec<Option<PathBuf>> =
            self.panes.iter().map(|p| p.current().map(|i| self.entries[i].path.clone())).collect();
        let old_selected = self.selected.and_then(|i| self.entries.get(i)).map(|e| e.path.clone());
        for (_, image) in self.thumbs.drain() {
            cx.drop_image(image, None);
        }
        self.order.clear();
        self.failed.clear();
        self.wanted.clear();
        self.epoch += 1;
        self.entries = Arc::new(items);
        self.id_index = self.entries.iter().enumerate().map(|(i, e)| (e.id, i)).collect();
        self.favorite_set = self.favorites.iter().copied().collect();
        let by_path: HashMap<&std::path::Path, usize> =
            self.entries.iter().enumerate().map(|(i, e)| (e.path.as_path(), i)).collect();
        self.selected = old_selected.and_then(|p| by_path.get(p.as_path()).copied());
        drop(by_path);
        self.rebuild_sidebar();
        for (ix, current) in old_current.into_iter().enumerate() {
            self.refresh_pane_items(ix, current);
        }
        self.recompute_shown();
        cx.notify();
    }

    fn rebuild_sidebar(&mut self) {
        let mut counts = vec![0usize; self.sources.len()];
        let mut folders: Vec<HashMap<String, usize>> = vec![HashMap::new(); self.sources.len()];
        for e in self.entries.iter() {
            for (si, s) in self.sources.iter().enumerate() {
                if let Ok(rel) = e.path.strip_prefix(&s.path) {
                    counts[si] += 1;
                    let mut comps = rel.components();
                    if let (Some(first), Some(_)) = (comps.next(), comps.next()) {
                        *folders[si].entry(first.as_os_str().to_string_lossy().into_owned()).or_default() += 1;
                    }
                    break;
                }
            }
        }
        self.source_counts = counts;
        self.side_folders = folders
            .into_iter()
            .enumerate()
            .map(|(si, m)| {
                let mut v: Vec<SideFolder> = m
                    .into_iter()
                    .map(|(name, count)| SideFolder { path: self.sources[si].path.join(&name), name, count })
                    .collect();
                v.sort_by(|a, b| media::natural_cmp(&a.path, &b.path));
                v
            })
            .collect();
    }

    /// Recomputes which files the grid shows from scope, kind and sort.
    pub(crate) fn recompute_shown(&mut self) {
        let e = &self.entries;
        let mut shown: Vec<usize> = match &self.scope {
            Scope::All => (0..e.len()).collect(),
            Scope::Favorites => self.favorites.iter().filter_map(|id| self.id_index.get(id).copied()).collect(),
            Scope::Folder(p) => (0..e.len()).filter(|&i| e[i].path.starts_with(p)).collect(),
        };
        shown.retain(|&i| match self.kind {
            KindFilter::All => true,
            KindFilter::Photos => e[i].kind == Kind::Image,
            KindFilter::Videos => e[i].kind == Kind::Video,
        });
        match self.sort {
            // Entries are already in natural path order.
            SortBy::Name => {
                if self.scope != Scope::Favorites {
                    shown.sort_unstable();
                }
            }
            SortBy::Date => shown.sort_by_key(|&i| std::cmp::Reverse(e[i].mtime)),
            SortBy::Size => shown.sort_by_key(|&i| std::cmp::Reverse(e[i].size)),
        }
        self.shown = shown;
        self.rows_dirty = true;
    }

    /// Rebuilds grid rows when filters, entries or the column count changed.
    pub(crate) fn ensure_rows(&mut self) {
        if !self.rows_dirty && self.rows_cols == self.cols {
            return;
        }
        self.rows = grid::build(&self.entries, &self.shown, self.cols);
        self.rows_cols = self.cols;
        self.rows_dirty = false;
        self.list.reset(self.rows.rows.len());
        match self.selected {
            Some(i) if self.rows.contains(i) => self.reveal(i),
            _ => self.selected = self.rows.order.first().copied(),
        }
        if let Some(i) = self.reveal_after_resize.take() {
            self.reveal(i);
        }
        if let Some((entry, frac, py)) = self.resize_anchor.take()
            && let Some(row) = self.rows.row_of(entry)
        {
            let h = self.cell_w.max(1.0);
            let top = (row as f32 * h + frac * h - py).max(0.0);
            let ix = (top / h).floor();
            self.list.scroll_to(ListOffset { item_ix: ix as usize, offset_in_item: px(top - ix * h) });
        }
    }

    /// The entry at (x, y) in the grid list's coordinates, with where in its
    /// tile the point falls (fraction of the row height) and y itself.
    pub(crate) fn anchor_at(&self, x: f32, y: f32) -> Option<(usize, f32, f32)> {
        let h = self.cell_w.max(1.0);
        let top = self.list.logical_scroll_top();
        let s = top.item_ix as f32 * h + f32::from(top.offset_in_item) + y;
        let row = (s / h).floor().max(0.0) as usize;
        let frac = (s - row as f32 * h) / h;
        let items = self.rows.rows.get(row)?;
        let col = ((x / h).floor().max(0.0) as usize).min(items.len().checked_sub(1)?);
        Some((items[col], frac, y))
    }

    pub(crate) fn add_folders(&mut self, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: Some(i18n::t("onboard.folders.add").into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await
                && !paths.is_empty()
            {
                let _ = this.update(cx, |this, cx| {
                    if this.screen == Screen::Onboarding {
                        for p in paths {
                            if !this.pending_sources.contains(&p) {
                                this.pending_sources.push(p);
                            }
                        }
                        cx.notify();
                    } else {
                        this.load_library(paths, cx);
                    }
                });
            }
        })
        .detach();
    }

    /// Onboarding: register the picked folders and start indexing.
    pub(crate) fn finish_folder_step(&mut self, cx: &mut Context<Self>) {
        let add = std::mem::take(&mut self.pending_sources);
        if self.register_app && desktop::supported() {
            // Off the UI thread: Windows starts PowerShell for the shortcut.
            std::thread::spawn(|| {
                if let Err(e) = desktop::install() {
                    eprintln!("adding rosier to the app menu failed: {e}");
                }
            });
        }
        // Reading is quick; the library fills in as it goes.
        self.screen = Screen::Browse;
        self.load_library(add, cx);
        cx.notify();
    }

    /// Hides a folder inside a source from the library, or shows it again.
    pub(crate) fn set_hidden(&mut self, path: PathBuf, hidden: bool, cx: &mut Context<Self>) {
        if hidden && matches!(&self.scope, Scope::Folder(p) if p.starts_with(&path)) {
            self.scope = Scope::All;
        }
        let db_path = self.db_path.clone();
        cx.spawn(async move |this, cx| {
            let _ = cx
                .background_executor()
                .spawn(async move {
                    let conn = db::open(&db_path)?;
                    db::set_excluded(&conn, &path, hidden)
                })
                .await;
            let _ = this.update(cx, |this, cx| this.load_library(Vec::new(), cx));
        })
        .detach();
    }

    /// Forgets a source folder (the files on disk are untouched).
    pub(crate) fn remove_source(&mut self, id: i64, cx: &mut Context<Self>) {
        if let Some(src) = self.sources.iter().find(|s| s.id == id)
            && matches!(&self.scope, Scope::Folder(p) if p.starts_with(&src.path))
        {
            self.scope = Scope::All;
        }
        let path = self.db_path.clone();
        cx.spawn(async move |this, cx| {
            let _ = cx
                .background_executor()
                .spawn(async move {
                    let conn = db::open(&path)?;
                    db::remove_source(&conn, id)
                })
                .await;
            let _ = this.update(cx, |this, cx| this.load_library(Vec::new(), cx));
        })
        .detach();
    }

    pub(crate) fn toggle_favorite(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(id) = self.entries.get(i).map(|e| e.id) else { return };
        let on = !self.favorite_set.contains(&id);
        if on {
            self.favorites.push(id);
            self.favorite_set.insert(id);
        } else {
            self.favorites.retain(|&f| f != id);
            self.favorite_set.remove(&id);
        }
        if self.scope == Scope::Favorites {
            self.recompute_shown();
        }
        for ix in 0..self.panes.len() {
            if self.panes[ix].source == Some(PaneSource::Favorites) {
                let cur = self.panes[ix].current().map(|c| self.entries[c].path.clone());
                self.refresh_pane_items(ix, cur);
            }
        }
        let path = self.db_path.clone();
        cx.background_executor()
            .spawn(async move {
                if let Ok(conn) = db::open(&path) {
                    let _ = db::set_favorite(&conn, id, on);
                }
            })
            .detach();
        cx.notify();
    }

    pub(crate) fn is_favorite(&self, i: usize) -> bool {
        self.entries.get(i).is_some_and(|e| self.favorite_set.contains(&e.id))
    }

    // ---- Thumbnails ----------------------------------------------------

    /// Switches thumbnail resolution (after a tile resize or a move to a screen
    /// with another scale factor) and drops the ones made at the old size.
    pub(crate) fn set_thumb_side(&mut self, side: u32, cx: &mut Context<Self>) {
        if self.thumb_side == side {
            return;
        }
        self.thumb_side = side;
        for (_, image) in self.thumbs.drain() {
            cx.drop_image(image, None);
        }
        self.order.clear();
        self.failed.clear();
        self.epoch += 1;
    }

    /// Refreshes the ambient backdrop when the selection moves.
    pub(crate) fn update_ambient(&mut self, cx: &mut Context<Self>) {
        let Some(i) = self.selected else { return };
        if self.ambient_for == Some(i) {
            return;
        }
        self.ambient_for = Some(i);
        let Some(entry) = self.entries.get(i).cloned() else { return };
        cx.spawn(async move |this, cx| {
            let res = cx
                .background_executor()
                .spawn(async move { thumb::cached(&entry, thumb::SQUARE_PX).map(|b| glass::ambient(&b)) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.ambient_for != Some(i) {
                    return;
                }
                if let Some(image) = res.and_then(to_render_image)
                    && let Some(old) = this.ambient.replace(image)
                {
                    cx.drop_image(old, None);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn needs_thumb(&self, i: usize) -> bool {
        !self.thumbs.contains_key(&i) && !self.failed.contains(&i)
    }

    /// Hands this frame's wanted tiles to the workers, replacing older work.
    pub(crate) fn flush_wanted(&mut self) {
        let jobs: Vec<thumbpool::Job> = self
            .wanted
            .iter()
            .filter(|&&i| self.needs_thumb(i))
            .map(|&i| thumbpool::Job { i, entry: self.entries[i].clone(), side: self.thumb_side, epoch: self.epoch })
            .collect();
        self.pending = jobs.len();
        self.pool.set_wanted(jobs);
    }

    fn on_thumb(&mut self, d: thumbpool::Done, cx: &mut Context<Self>) {
        if d.epoch != self.epoch || d.side != self.thumb_side || self.thumbs.contains_key(&d.i) {
            return;
        }
        match d.image.and_then(to_render_image) {
            Some(image) => {
                if d.cached {
                    self.from_cache += 1;
                } else {
                    self.generated += 1;
                }
                self.thumbs.insert(d.i, image);
                self.order.push_back(d.i);
                self.evict(cx);
            }
            None => {
                self.failed.insert(d.i);
            }
        }
        self.pending = self.pending.saturating_sub(1);
        cx.notify();
    }

    /// Drops the oldest thumbnails that are off screen once over budget.
    fn evict(&mut self, cx: &mut Context<Self>) {
        let mut guard = self.order.len();
        let max = (THUMB_BUDGET_BYTES / (self.thumb_side as usize * self.thumb_side as usize * 4)).max(96);
        while self.thumbs.len() > max && guard > 0 {
            guard -= 1;
            let Some(i) = self.order.pop_front() else { break };
            if self.visible.contains(&i) {
                self.order.push_back(i);
                continue;
            }
            if let Some(image) = self.thumbs.remove(&i) {
                cx.drop_image(image, None);
            }
        }
    }

    // ---- Grid selection --------------------------------------------------

    pub(crate) fn select(&mut self, i: usize) {
        self.selected = Some(i);
        self.reveal(i);
    }

    fn reveal(&mut self, i: usize) {
        if let Some(row) = self.rows.row_of(i) {
            if row < self.list.logical_scroll_top().item_ix {
                self.list.scroll_to(ListOffset { item_ix: row, offset_in_item: px(0.0) });
            } else {
                self.list.scroll_to_reveal_item(row);
            }
        }
    }

    fn step_selection(&mut self, delta: isize) {
        let n = self.rows.order.len();
        if n == 0 {
            return;
        }
        let pos = self.selected.and_then(|i| self.rows.position(i)).unwrap_or(0);
        let next = (pos as isize + delta).clamp(0, n as isize - 1) as usize;
        self.select(self.rows.order[next]);
    }

    fn vertical_selection(&mut self, rows: isize) {
        let Some(cur) = self.selected.or_else(|| self.rows.order.first().copied()) else { return };
        let next = self.rows.vertical_clamped(cur, rows);
        self.select(next);
    }

    fn page_rows(&self) -> usize {
        ((self.grid_h / self.cell_w.max(1.0)).floor() as usize).max(1)
    }

    // ---- Split view ------------------------------------------------------

    /// Files a pane plays for `source`, in order.
    fn items_for(&self, source: &PaneSource) -> Vec<usize> {
        match source {
            PaneSource::Favorites => self.favorites.iter().filter_map(|id| self.id_index.get(id).copied()).collect(),
            PaneSource::Folder(dir) => {
                (0..self.entries.len()).filter(|&k| self.entries[k].path.parent() == Some(dir.as_path())).collect()
            }
        }
    }

    fn refresh_pane_items(&mut self, ix: usize, current: Option<PathBuf>) {
        let Some(source) = self.panes[ix].source.clone() else { return };
        let items = self.items_for(&source);
        let pos = current
            .and_then(|p| items.iter().position(|&k| self.entries[k].path == p))
            .unwrap_or(0)
            .min(items.len().saturating_sub(1));
        let pane = &mut self.panes[ix];
        pane.items = items;
        pane.pos = pos;
    }

    /// Plays entry `i` in pane `ix`, with the rest of its folder (or of the
    /// favorites, when picked from there) queued around it.
    pub(crate) fn play_in_pane(&mut self, ix: usize, i: usize, cx: &mut Context<Self>) {
        let source = if self.scope == Scope::Favorites && self.is_favorite(i) {
            PaneSource::Favorites
        } else {
            match self.entries[i].path.parent() {
                Some(p) => PaneSource::Folder(p.to_path_buf()),
                None => return,
            }
        };
        let items = self.items_for(&source);
        let pos = items.iter().position(|&k| k == i).unwrap_or(0);
        let pane = &mut self.panes[ix];
        pane.source = Some(source);
        pane.items = items;
        pane.pos = pos;
        pane.paused = false;
        self.picking_for = None;
        // With picture in picture open, the main window stays on the library
        // so the user can keep sending files to the PiP panes.
        if self.pip.is_none() {
            self.screen = Screen::Split;
        }
        self.set_focus(ix);
        self.resume_videos();
        self.load_current(ix, cx);
        cx.notify();
    }

    /// Opens entry `i` from the grid: into the pane being picked for, or the
    /// focused pane.
    pub(crate) fn open(&mut self, i: usize, cx: &mut Context<Self>) {
        let ix = self.picking_for.unwrap_or(self.focused).min(self.panes.len() - 1);
        self.play_in_pane(ix, i, cx);
    }

    /// Shows `panes[ix].items[pos]`: decodes an image, or starts a video.
    pub(crate) fn load_current(&mut self, ix: usize, cx: &mut Context<Self>) {
        let muted = ix != self.focused;
        let pane = &mut self.panes[ix];
        pane.video = None;
        pane.error = None;
        pane.time = (0.0, 0.0);
        pane.zoom = 1.0;
        pane.pan = (0.0, 0.0);
        pane.drag = None;
        pane.generation += 1;
        pane.shown_at = Instant::now();
        let generation = pane.generation;
        let Some(entry_ix) = pane.current() else { return };
        let entry = self.entries[entry_ix].clone();
        match entry.kind {
            Kind::Image => {
                let long = pane.px_size.0.max(pane.px_size.1).max(256);
                pane.decoded_long = long;
                cx.spawn(async move |this, cx| {
                    let res = cx
                        .background_executor()
                        .spawn(async move {
                            let b = thumb::decode_image(&entry, long)?;
                            let strip = glass::strip(&b);
                            Ok::<_, anyhow::Error>((b, strip))
                        })
                        .await;
                    let _ = this.update(cx, |this, cx| {
                        let Some(pane) = this.panes.get_mut(ix) else { return };
                        if pane.generation != generation {
                            return;
                        }
                        match res.ok().and_then(|(b, s)| Some((to_render_image(b)?, s))) {
                            Some((image, strip)) => {
                                if let Some(old) = pane.frame.replace(image) {
                                    cx.drop_image(old, None);
                                }
                                pane.glass_src = Some(strip);
                            }
                            None => pane.error = Some(i18n::t("pane.error").into()),
                        }
                        pane.shown_at = Instant::now();
                        this.refresh_glass(ix, cx);
                        cx.notify();
                    });
                })
                .detach();
            }
            Kind::Video => {
                let looping = !pane.slideshow;
                match Video::start(&entry.path, muted, looping, pane.volume) {
                    Ok((video, rx)) => {
                        video.set_target(pane.px_size.0, pane.px_size.1);
                        video.set_paused(pane.paused);
                        pane.video = Some(video);
                        cx.spawn(async move |this, cx| {
                            while let Ok(msg) = rx.recv().await {
                                let keep = this
                                    .update(cx, |this, cx| {
                                        let Some(pane) = this.panes.get_mut(ix) else { return false };
                                        if pane.generation != generation {
                                            return false;
                                        }
                                        match msg {
                                            Msg::Frame(b, s) => {
                                                if let Some(image) = to_render_image(b)
                                                    && let Some(old) = pane.frame.replace(image)
                                                {
                                                    cx.drop_image(old, None);
                                                }
                                                pane.glass_src = Some(s);
                                                this.refresh_glass(ix, cx);
                                                cx.notify();
                                                true
                                            }
                                            Msg::Ended => {
                                                this.advance(ix, 1, cx);
                                                false
                                            }
                                            Msg::Failed => {
                                                pane.error = Some(i18n::t("pane.error").into());
                                                cx.notify();
                                                false
                                            }
                                        }
                                    })
                                    .unwrap_or(false);
                                if !keep {
                                    break;
                                }
                            }
                        })
                        .detach();
                    }
                    Err(_) => pane.error = Some(i18n::t("pane.error").into()),
                }
            }
        }
        cx.notify();
    }

    /// Zooms pane `ix` by `factor` around the point (cx_, cy_) given relative
    /// to the pane's center, keeping that point under the pointer.
    pub(crate) fn zoom_pane(&mut self, ix: usize, factor: f32, at: (f32, f32), cx: &mut Context<Self>) {
        let p = &mut self.panes[ix];
        let old = p.zoom;
        // Below 1 the image shrinks inside the pane; above 1 it pans.
        let new = (old * factor).clamp(0.25, 16.0);
        if (new - old).abs() < f32::EPSILON {
            return;
        }
        // The image point under the pointer stays put.
        let (ux, uy) = ((at.0 - p.pan.0) / old, (at.1 - p.pan.1) / old);
        p.zoom = new;
        p.pan = if new <= 1.0 { (0.0, 0.0) } else { (at.0 - ux * new, at.1 - uy * new) };
        if (new - 1.0).abs() < 0.04 {
            // Snap back to exactly "fit" when passing through it.
            p.zoom = 1.0;
            p.pan = (0.0, 0.0);
        }
        // Zoomed past what was decoded: decode the image sharper.
        let need = ((p.px_size.0.max(p.px_size.1) as f32) * new).min(8192.0) as u32;
        if p.video.is_none() && need > p.decoded_long + p.decoded_long / 4 {
            p.decoded_long = need;
            let generation = p.generation;
            if let Some(i) = p.current() {
                let entry = self.entries[i].clone();
                cx.spawn(async move |this, cx| {
                    let res = cx.background_executor().spawn(async move { thumb::decode_image(&entry, need) }).await;
                    let _ = this.update(cx, |this, cx| {
                        let Some(pane) = this.panes.get_mut(ix) else { return };
                        if pane.generation != generation {
                            return;
                        }
                        if let Some(image) = res.ok().and_then(to_render_image)
                            && let Some(old) = pane.frame.replace(image)
                        {
                            cx.drop_image(old, None);
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
        }
        cx.notify();
    }

    /// Re-cuts the glass background for pane `ix` from its latest blurred
    /// strip and the last known position of its controls.
    pub(crate) fn refresh_glass(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(pane) = self.panes.get_mut(ix) else { return };
        let Some(src) = &pane.glass_src else { return };
        // The whole bottom strip, stretched under the whole bar: stable while
        // zooming or panning, and frosted edge to edge.
        let cut = glass::crop(src, [0.0, 0.0, 1.0, 1.0]);
        if let Some(image) = to_render_image(cut)
            && let Some(old) = pane.glass.replace(image)
        {
            cx.drop_image(old, None);
        }
    }

    pub(crate) fn advance(&mut self, ix: usize, delta: isize, cx: &mut Context<Self>) {
        let pane = &mut self.panes[ix];
        let n = pane.items.len();
        if n == 0 {
            return;
        }
        pane.pos = if pane.shuffle && delta > 0 && n > 1 {
            // Anything but the current item.
            (pane.pos + 1 + self.rng.below(n - 1)) % n
        } else {
            (pane.pos as isize + delta).rem_euclid(n as isize) as usize
        };
        self.load_current(ix, cx);
    }

    pub(crate) fn set_split(&mut self, n: usize, cx: &mut Context<Self>) {
        self.split = n;
        for p in self.panes.drain(n.min(self.panes.len())..) {
            for img in [p.frame, p.glass].into_iter().flatten() {
                cx.drop_image(img, None);
            }
        }
        while self.panes.len() < n {
            self.panes.push(Pane::empty());
        }
        if self.focused >= n {
            self.set_focus(0);
        }
        // Point at the first empty pane so the next pick fills it.
        if let Some(empty) = self.panes.iter().position(|p| p.source.is_none()) {
            self.set_focus(empty);
        }
        self.screen = Screen::Split;
        self.resume_videos();
        cx.notify();
    }

    /// Moves keyboard focus (and the sound) to pane `i`.
    pub(crate) fn set_focus(&mut self, i: usize) {
        self.focused = i;
        for (k, p) in self.panes.iter().enumerate() {
            if let Some(v) = &p.video {
                v.set_muted(k != i);
            }
        }
    }

    pub(crate) fn toggle_pause(&mut self, ix: usize) {
        let p = &mut self.panes[ix];
        p.paused = !p.paused;
        p.shown_at = Instant::now();
        if let Some(v) = &p.video {
            v.set_paused(p.paused);
        }
    }

    pub(crate) fn toggle_slideshow(&mut self, ix: usize) {
        let p = &mut self.panes[ix];
        p.slideshow = !p.slideshow;
        p.shown_at = Instant::now();
        if let Some(v) = &p.video {
            v.set_looping(!p.slideshow);
        }
    }

    /// Steps pane `ix`'s slideshow interval by one second, within 1 to 60.
    pub(crate) fn step_interval(&mut self, ix: usize, dir: i32) {
        let p = &mut self.panes[ix];
        p.interval = Duration::from_secs(next_interval(p.interval.as_secs(), dir));
        p.shown_at = Instant::now();
    }

    pub(crate) fn set_volume(&mut self, ix: usize, vol: f64) {
        let p = &mut self.panes[ix];
        p.volume = vol.clamp(0.0, 100.0);
        if let Some(v) = &p.video {
            v.set_volume(p.volume);
        }
    }

    fn pause_videos(&self) {
        // Picture in picture keeps everything playing.
        if self.pip.is_some() {
            return;
        }
        for p in &self.panes {
            if let Some(v) = &p.video {
                v.set_paused(true);
            }
        }
    }

    fn resume_videos(&self) {
        for p in &self.panes {
            if let Some(v) = &p.video {
                v.set_paused(p.paused);
            }
        }
    }

    /// Opens (or closes) picture in picture: the split view in a small,
    /// chrome-less window kept above others.
    pub(crate) fn toggle_pip(&mut self, cx: &mut Context<Self>) {
        // Opening or closing a window from inside this update would make the
        // PiP view read Rosier while it is still borrowed (gpui panics), so
        // both happen after the current update finishes.
        if let Some(handle) = self.pip.take() {
            cx.defer(move |app| {
                let _ = handle.update(app, |_, window, _| window.remove_window());
            });
            cx.notify();
            return;
        }
        if self.panes.iter().all(|p| p.source.is_none()) {
            return;
        }
        let me = cx.entity();
        cx.defer(move |app| {
            if let Some(handle) = pip::open(me.clone(), app) {
                me.update(app, |this, cx| {
                    this.pip = Some(handle);
                    this.resume_videos();
                    cx.notify();
                });
            }
        });
    }

    /// Whether pane `ix` shows its controls: the pointer is over it and has
    /// moved recently, or the user is dragging.
    pub(crate) fn controls_visible(&self, ix: usize) -> bool {
        self.hover_pane == Some(ix)
            && (self.pointer_moved_at.elapsed() < CONTROLS_IDLE || self.panes.get(ix).is_some_and(|p| p.drag.is_some()))
    }

    /// Records pointer movement over pane `ix`.
    pub(crate) fn pointer_moved(&mut self, ix: Option<usize>, cx: &mut Context<Self>) {
        let was = ix.map(|i| self.controls_visible(i)).unwrap_or(false);
        self.pointer_moved_at = Instant::now();
        if ix.is_some() {
            self.hover_pane = ix;
        }
        if !was {
            cx.notify();
        }
    }

    /// From PiP: bring the main window forward on the library, ready to
    /// send a file to the focused PiP pane.
    pub(crate) fn show_library_for_pip(&mut self, cx: &mut Context<Self>) {
        self.screen = Screen::Browse;
        self.picking_for = None;
        if let Some(main) = self.main_window {
            cx.defer(move |app| {
                let _ = main.update(app, |_, window, _| window.activate_window());
            });
        }
        cx.notify();
    }

    /// Switches the display language and remembers it for next time.
    pub(crate) fn set_language(&mut self, lang: usize, cx: &mut Context<Self>) {
        i18n::set(lang);
        self.lang_menu = false;
        let path = lang_file(&self.db_path);
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, i18n::LANGS[i18n::current()].0);
        cx.notify();
    }

    pub(crate) fn go_browse(&mut self, picking_for: Option<usize>, cx: &mut Context<Self>) {
        // Leaving a split with empty panes: the next pick fills the first one.
        self.picking_for = picking_for
            .or_else(|| (self.split > 1).then(|| self.panes.iter().position(|p| p.source.is_none())).flatten());
        self.screen = Screen::Browse;
        self.pause_videos();
        cx.notify();
    }

    pub(crate) fn go_split(&mut self, cx: &mut Context<Self>) {
        self.picking_for = None;
        self.screen = Screen::Split;
        self.resume_videos();
        cx.notify();
    }

    // ---- Keyboard ------------------------------------------------------

    fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = ev.keystroke.key.as_str();
        if key == "f11" {
            window.toggle_fullscreen();
            cx.notify();
            return;
        }
        if key == "?" || (key == "/" && ev.keystroke.modifiers.shift) {
            self.show_help = !self.show_help;
            cx.notify();
            return;
        }
        if self.show_help && key == "escape" {
            self.show_help = false;
            cx.notify();
            return;
        }
        if key == "b" && ev.keystroke.modifiers.control {
            self.sidebar_visible = !self.sidebar_visible;
            cx.notify();
            return;
        }
        if key == "escape" && window.is_fullscreen() {
            window.toggle_fullscreen();
            cx.notify();
            return;
        }
        match (self.screen, key) {
            (Screen::Onboarding, _) => return,
            (Screen::Browse, "right" | "l") => self.step_selection(1),
            (Screen::Browse, "left" | "h") => self.step_selection(-1),
            (Screen::Browse, "down" | "j") => self.vertical_selection(1),
            (Screen::Browse, "up" | "k") => self.vertical_selection(-1),
            (Screen::Browse, "pagedown") => self.vertical_selection(self.page_rows() as isize),
            (Screen::Browse, "pageup") => self.vertical_selection(-(self.page_rows() as isize)),
            (Screen::Browse, "home") => {
                if let Some(&first) = self.rows.order.first() {
                    self.select(first);
                }
            }
            (Screen::Browse, "end") => {
                if let Some(&last) = self.rows.order.last() {
                    self.select(last);
                }
            }
            (Screen::Browse, "enter") => {
                if let Some(i) = self.selected {
                    self.open(i, cx);
                }
            }
            (Screen::Browse, "f") => {
                if let Some(i) = self.selected {
                    self.toggle_favorite(i, cx);
                }
            }
            (Screen::Browse, "escape") => {
                if self.picking_for.is_some() || self.panes.iter().any(|p| p.source.is_some()) {
                    self.go_split(cx);
                }
            }
            (_, "1") => self.set_split(1, cx),
            (_, "2") => {
                // Pressing 2 again flips stacked / side by side.
                if self.split == 2 && self.screen == Screen::Split {
                    self.split_side = !self.split_side;
                }
                self.set_split(2, cx);
            }
            (_, "4") => self.set_split(4, cx),
            (Screen::Split, "escape") => self.go_browse(None, cx),
            (Screen::Split, "tab") => {
                let next = (self.focused + 1) % self.panes.len();
                self.set_focus(next);
            }
            (Screen::Split, "right" | "l") => self.advance(self.focused, 1, cx),
            (Screen::Split, "left" | "h") => self.advance(self.focused, -1, cx),
            (Screen::Split, "space") => {
                // Images: Space starts the slideshow, then pauses/resumes it.
                // Video: play/pause.
                let p = &self.panes[self.focused];
                if p.video.is_none() && !p.slideshow {
                    self.toggle_slideshow(self.focused);
                    self.panes[self.focused].paused = false;
                } else {
                    self.toggle_pause(self.focused);
                }
            }
            (Screen::Split, "0") => {
                let p = &mut self.panes[self.focused];
                p.zoom = 1.0;
                p.pan = (0.0, 0.0);
            }
            (Screen::Split, "s") => self.toggle_slideshow(self.focused),
            (_, "p") => self.toggle_pip(cx),
            (Screen::Split, "r") => {
                let p = &mut self.panes[self.focused];
                p.shuffle = !p.shuffle;
            }
            (Screen::Split, "f") => {
                if let Some(i) = self.panes[self.focused].current() {
                    self.toggle_favorite(i, cx);
                }
            }
            (Screen::Split, "up") => self.set_volume(self.focused, self.panes[self.focused].volume + 5.0),
            (Screen::Split, "down") => self.set_volume(self.focused, self.panes[self.focused].volume - 5.0),
            (Screen::Split, "=" | "+") => self.step_interval(self.focused, 1),
            (Screen::Split, "-") => self.step_interval(self.focused, -1),
            (Screen::Split, "]") => {
                if let Some(v) = &self.panes[self.focused].video {
                    v.seek(10.0);
                }
            }
            (Screen::Split, "[") => {
                if let Some(v) = &self.panes[self.focused].video {
                    v.seek(-10.0);
                }
            }
            _ => return,
        }
        cx.notify();
    }
}

/// `n` with the reader's digit grouping: 1,234 / 1.234 / 1 234.
pub(crate) fn thousands(n: usize) -> String {
    let sep = i18n::number_seps().0;
    let s = n.to_string();
    let mut out = String::new();
    for (k, ch) in s.chars().enumerate() {
        if k > 0 && (s.len() - k).is_multiple_of(3) {
            out.push(sep);
        }
        out.push(ch);
    }
    out
}

/// File size with the reader's decimal mark: 1.5 MB / 1,5 MB.
pub(crate) fn human_size(bytes: u64) -> String {
    let b = bytes as f64;
    let (v, unit) = if b >= 1e9 {
        (format!("{:.1}", b / 1e9), "GB")
    } else if b >= 1e6 {
        (format!("{:.1}", b / 1e6), "MB")
    } else {
        (format!("{:.0}", b / 1e3), "KB")
    };
    let dec = i18n::number_seps().1;
    format!("{}\u{a0}{unit}", v.replace('.', &dec.to_string()))
}

impl Render for Rosier {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // GNOME (and other desktops without server-side decorations) leave
        // the title bar to the app; draw one, except in full screen.
        let csd = matches!(window.window_decorations(), gpui::Decorations::Client { .. }) && !window.is_fullscreen();
        self.titlebar_h = if csd { ui::TITLEBAR_H } else { 0.0 };
        let body = match self.screen {
            Screen::Onboarding => self.render_onboarding(cx),
            Screen::Browse => self.render_browse(window, cx),
            Screen::Split => self.render_split(window, cx),
        };
        let help = self.show_help.then(|| self.render_help(cx));
        div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .text_color(theme::text())
            .children(csd.then(|| ui::titlebar(window)))
            .child(div().relative().flex_grow().min_h_0().child(body))
            .children(help)
            .children(csd.then(|| ui::resize_edges(window)).into_iter().flatten())
    }
}

/// The slideshow interval one step from `secs`: one second per step, from 1
/// to 60 seconds.
fn next_interval(secs: u64, dir: i32) -> u64 {
    if dir > 0 { (secs + 1).min(60) } else { secs.saturating_sub(1).max(1) }
}

/// Where the chosen display language is kept: beside the library database.
fn lang_file(db_path: &std::path::Path) -> PathBuf {
    db_path.with_file_name("lang")
}

/// `rosier install-desktop`: adds rosier to the app menu (Linux) or the
/// Start menu (Windows) for this user. See `desktop`.
fn install_desktop() -> anyhow::Result<()> {
    for p in desktop::install()? {
        println!("installed {}", p.display());
    }
    Ok(())
}

fn main() -> anyhow::Result<()> {
    env_logger::init();
    mpv::init_quiet_logging();
    let mut args = std::env::args().skip(1);
    let first = args.next();
    match first.as_deref() {
        Some("-h" | "--help") => {
            println!(
                "rosier {}\n\nUsage:\n  rosier [FOLDER...]         open rosier, adding each FOLDER to the library\n  rosier install-desktop     add rosier to the app menu (Linux) or Start menu (Windows)\n  rosier --version",
                env!("CARGO_PKG_VERSION")
            );
            return Ok(());
        }
        Some("-V" | "--version") => {
            println!("rosier {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Some("install-desktop") => return install_desktop(),
        #[cfg(feature = "devtools")]
        Some(cmd) if bench::COMMANDS.contains(&cmd) => return bench::run_command(cmd, args.collect()),
        _ => {}
    }
    // Folders on the command line (or from "Open with" in a file manager)
    // are added to the library; for a file, its folder is.
    let initial: Vec<PathBuf> = first
        .into_iter()
        .chain(args)
        .map(PathBuf::from)
        .filter_map(|p| if p.is_dir() { Some(p) } else { p.parent().map(Path::to_path_buf) })
        .collect();
    let db_path = std::env::var_os("ROSIER_DB").map(PathBuf::from).unwrap_or_else(db::default_path);

    i18n::init(std::fs::read_to_string(lang_file(&db_path)).ok().as_deref());
    // The menu entry's program is gone (moved or deleted): point it here.
    std::thread::spawn(desktop::refresh);
    Application::new().with_assets(assets::Assets).run(move |cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1440.0), px(920.0)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions { title: Some(i18n::t("app.title").into()), ..Default::default() }),
                window_decorations: Some(ui::decorations()),
                app_id: Some("rosier".into()),
                window_background: if theme::glass_window() {
                    gpui::WindowBackgroundAppearance::Blurred
                } else {
                    gpui::WindowBackgroundAppearance::Opaque
                },
                ..Default::default()
            },
            |window, cx| {
                let handle = window.window_handle();
                let view = cx.new(|cx| {
                    let mut r = Rosier::new(db_path.clone(), initial.clone(), cx);
                    r.main_window = Some(handle);
                    r
                });
                window.focus(&view.read(cx).focus);
                view
            },
        )
        .expect("open window");
        cx.activate(true);
    });
    Ok(())
}

#[cfg(test)]
mod interval_tests {
    use super::next_interval;

    #[test]
    fn slideshow_interval_moves_one_second_within_1_to_60() {
        assert_eq!(next_interval(5, 1), 6);
        assert_eq!(next_interval(5, -1), 4);
        assert_eq!(next_interval(1, -1), 1);
        assert_eq!(next_interval(60, 1), 60);
        assert_eq!(next_interval(0, -1), 1);
    }
}
