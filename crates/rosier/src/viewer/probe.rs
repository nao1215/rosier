//! What the tests look at behind the methods of `Viewer`, and what they set up.

use super::*;

impl Viewer {
    pub(crate) fn pip(&self) -> Option<gpui::WindowHandle<pip::PipView>> {
        self.pip
    }

    pub(crate) fn sync_settings(&self) -> bool {
        self.sync_settings
    }

    pub(crate) fn pip_opening(&self) -> bool {
        self.pip_opening
    }

    pub(crate) fn loupe(&self) -> Option<&crate::viewer::loupe::Loupe> {
        self.loupe.as_ref()
    }

    pub(crate) fn loupe_zoom(&self) -> f32 {
        self.loupe_zoom
    }

    pub(crate) fn early_page(&self) -> Option<&crate::viewer::EarlyPage> {
        self.early_page.as_ref()
    }

    pub(crate) fn crop_margins(&self) -> bool {
        self.crop_margins
    }

    pub(crate) fn strip(&self) -> &ui::filmstrip::Strip {
        &self.strip
    }

    pub(crate) fn menu_page(&self) -> (usize, f32) {
        self.menu_page
    }

    pub(crate) fn crisping(&self) -> Option<&crate::viewer::crisp::Making> {
        self.crisping.as_ref()
    }

    pub(crate) fn controls(&self) -> &controls::Controls {
        &self.controls
    }

    pub(crate) fn split_wide(&self) -> bool {
        self.split_wide
    }

    pub(crate) fn set_aside(&self) -> &BTreeMap<usize, split::SetAside> {
        &self.set_aside
    }

    pub(crate) fn split_side(&self) -> bool {
        self.split_side
    }

    pub(crate) fn show_info(&self) -> bool {
        self.show_info
    }

    pub(crate) fn sync_view(&self) -> bool {
        self.sync_view
    }

    pub(crate) fn recent(&self) -> Option<&RecentRow> {
        self.recent.as_ref()
    }

    pub(crate) fn bookmark_thumbs(&self) -> &HashMap<PathBuf, Option<Arc<RenderImage>>> {
        &self.bookmark_thumbs
    }

    pub(crate) fn fade(&self) -> bool {
        self.fade
    }

    pub(crate) fn copied(&self) -> Option<&(String, String, Instant)> {
        self.copied.as_ref()
    }

    pub(crate) fn away_since(&self) -> Option<Instant> {
        self.away_since
    }

    pub(crate) fn strip_mut(&mut self) -> &mut ui::filmstrip::Strip {
        &mut self.strip
    }

    pub(crate) fn controls_mut(&mut self) -> &mut controls::Controls {
        &mut self.controls
    }

    pub(crate) fn panes_mut(&mut self) -> &mut Vec<Pane> {
        &mut self.panes
    }

    pub(crate) fn set_sync_settings(&mut self, sync_settings: bool) {
        self.sync_settings = sync_settings;
    }

    pub(crate) fn set_picking_for(&mut self, picking_for: Option<usize>) {
        self.picking_for = picking_for;
    }

    pub(crate) fn set_loupe_zoom(&mut self, loupe_zoom: f32) {
        self.loupe_zoom = loupe_zoom;
    }

    pub(crate) fn set_early(&mut self, early: Option<crate::viewer::Early>) {
        self.early = early;
    }

    pub(crate) fn set_split_wide(&mut self, split_wide: bool) {
        self.split_wide = split_wide;
    }

    pub(crate) fn set_show_info(&mut self, show_info: bool) {
        self.show_info = show_info;
    }

    pub(crate) fn set_settings_shared(&mut self, settings_shared: Option<crate::prefs::PanePreferences>) {
        self.settings_shared = settings_shared;
    }

    pub(crate) fn set_recent(&mut self, recent: Option<RecentRow>) {
        self.recent = recent;
    }

    pub(crate) fn set_fade(&mut self, fade: bool) {
        self.fade = fade;
    }

    pub(crate) fn set_away_since(&mut self, away_since: Option<Instant>) {
        self.away_since = away_since;
    }

    /// Only the tables of keys and changes ask for it, which are tested on Linux.
    #[cfg(target_os = "linux")]
    pub(crate) fn show_clipping(&self) -> bool {
        self.show_clipping
    }

    #[cfg(target_os = "linux")]
    pub(crate) fn set_rng(&mut self, rng: Rng) {
        self.rng = rng;
    }
}
