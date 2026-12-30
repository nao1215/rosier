//! What the tests look at behind the methods of `Boards`, and what they set up.

use super::*;

impl Boards {
    pub(crate) fn board(&self) -> &Board {
        &self.board
    }

    pub(crate) fn picked(&self) -> &HashSet<u64> {
        &self.picked
    }

    pub(crate) fn window(&self) -> Option<WindowHandle<BoardView>> {
        self.window
    }

    pub(crate) fn pictures(&self) -> &HashMap<u64, Picture> {
        &self.pictures
    }

    pub(crate) fn dock(&self) -> Option<&Entity<BoardView>> {
        self.dock.as_ref()
    }

    pub(crate) fn list(&self) -> &[Listed] {
        &self.list
    }

    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn before(&self) -> Option<&Before> {
        self.before.as_ref()
    }

    pub(crate) fn at(&self) -> Option<At> {
        self.at
    }

    pub(crate) fn faces(&self) -> &HashMap<i64, Face> {
        &self.faces
    }

    pub(crate) fn looking(&self) -> Option<u64> {
        self.looking
    }

    pub(crate) fn draft(&self) -> Option<&Draft> {
        self.draft.as_ref()
    }

    pub(crate) fn place(&self) -> Option<Bounds<Pixels>> {
        self.place
    }

    pub(crate) fn dragged(&self) -> Option<&(Vec<PathBuf>, Option<Arc<RenderImage>>)> {
        self.dragged.as_ref()
    }

    pub(crate) fn apart(&self) -> bool {
        self.apart
    }

    pub(crate) fn unread(&self) -> Option<&'static str> {
        self.unread
    }

    pub(crate) fn over(&self) -> Option<(f32, f32)> {
        self.over
    }

    pub(crate) fn turn(&self) -> u64 {
        self.turn
    }

    pub(crate) fn plays(&self) -> &[Play] {
        &self.plays
    }

    pub(crate) fn tiny(&self) -> &HashMap<i64, Vec<Tiny>> {
        &self.tiny
    }

    pub(crate) fn dock_shown(&self) -> f32 {
        self.dock_shown
    }

    pub(crate) fn desk_scale(&self) -> Option<f32> {
        self.desk_scale
    }

    pub(crate) fn homing(&self) -> bool {
        self.homing
    }

    pub(crate) fn to_show(&self) -> Option<&HashSet<u64>> {
        self.show.as_ref()
    }

    pub(crate) fn plane(&self) -> Option<(f32, f32)> {
        self.plane
    }

    pub(crate) fn notes_hidden(&self) -> bool {
        self.notes_hidden
    }

    pub(crate) fn unpinned(&self) -> bool {
        self.unpinned
    }

    pub(crate) fn board_mut(&mut self) -> &mut Board {
        &mut self.board
    }

    pub(crate) fn pick(&mut self, picked: HashSet<u64>) {
        self.picked = picked;
    }

    pub(crate) fn pin(&mut self, pinned: bool) {
        self.unpinned = !pinned;
    }

    /// Takes the window to be there, on a desktop of that scale.
    pub(crate) fn put_window(&mut self, place: Option<Bounds<Pixels>>, desk_scale: Option<f32>) {
        (self.place, self.desk_scale) = (place, desk_scale);
    }

    pub(crate) fn widen_dock(&mut self, w: f32) {
        self.dock_w = w;
    }
}
