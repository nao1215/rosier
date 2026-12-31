//! What the tests look at behind the methods of `Boards`, and what they set up.

use super::*;
use crate::render_images::Drawable;

impl Boards {
    /// Whether something done to the boards is still to be saved.
    pub(crate) fn owes(&self) -> bool {
        self.shelf.saving.owes()
    }

    pub(crate) fn board(&self) -> &Board {
        &self.desk.board
    }

    pub(crate) fn picked(&self) -> &HashSet<u64> {
        &self.desk.picked
    }

    pub(crate) fn window(&self) -> Option<WindowHandle<BoardView>> {
        self.stand.window
    }

    pub(crate) fn pictures(&self) -> &HashMap<u64, Picture> {
        &self.desk.pictures
    }

    pub(crate) fn dock(&self) -> Option<&Entity<BoardView>> {
        self.stand.dock.as_ref()
    }

    pub(crate) fn list(&self) -> &[Listed] {
        &self.shelf.list
    }

    pub(crate) fn name(&self) -> &str {
        &self.desk.name
    }

    pub(crate) fn at(&self) -> Option<At> {
        self.gallery.at
    }

    pub(crate) fn faces(&self) -> &HashMap<i64, Face> {
        &self.gallery.faces
    }

    pub(crate) fn looking(&self) -> Option<u64> {
        self.desk.looking
    }

    pub(crate) fn draft(&self) -> Option<&Draft> {
        self.desk.draft.as_ref()
    }

    pub(crate) fn place(&self) -> Option<Bounds<Pixels>> {
        self.stand.place
    }

    pub(crate) fn dragged(&self) -> Option<&(Vec<PathBuf>, Option<Drawable>)> {
        self.carried.dragged.as_ref()
    }

    pub(crate) fn apart(&self) -> bool {
        self.stand.apart
    }

    pub(crate) fn unread(&self) -> Option<&'static str> {
        self.shelf.unread
    }

    pub(crate) fn over(&self) -> Option<(f32, f32)> {
        self.carried.over
    }

    pub(crate) fn turn(&self) -> u64 {
        self.desk.turn
    }

    pub(crate) fn plays(&self) -> &[Play] {
        &self.plays.all
    }

    pub(crate) fn tiny(&self) -> &HashMap<i64, Vec<Tiny>> {
        &self.gallery.tiny
    }

    pub(crate) fn dock_shown(&self) -> f32 {
        self.stand.dock_shown
    }

    pub(crate) fn desk_scale(&self) -> Option<f32> {
        self.stand.desk_scale
    }

    pub(crate) fn homing(&self) -> bool {
        self.stand.homing
    }

    pub(crate) fn to_show(&self) -> Option<&HashSet<u64>> {
        self.desk.show.as_ref()
    }

    pub(crate) fn plane(&self) -> Option<(f32, f32)> {
        self.stand.plane
    }

    pub(crate) fn notes_hidden(&self) -> bool {
        self.desk.notes_hidden
    }

    pub(crate) fn unpinned(&self) -> bool {
        self.stand.unpinned
    }

    pub(crate) fn board_mut(&mut self) -> &mut Board {
        &mut self.desk.board
    }

    pub(crate) fn pick(&mut self, picked: HashSet<u64>) {
        self.desk.picked = picked;
    }

    pub(crate) fn pin(&mut self, pinned: bool) {
        self.stand.unpinned = !pinned;
    }

    /// Takes the window to be there, on a desktop of that scale.
    pub(crate) fn put_window(&mut self, place: Option<Bounds<Pixels>>, desk_scale: Option<f32>) {
        (self.stand.place, self.stand.desk_scale) = (place, desk_scale);
    }

    pub(crate) fn widen_dock(&mut self, w: f32) {
        self.stand.dock_w = w;
    }
}
