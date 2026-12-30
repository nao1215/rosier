//! What the rest of rosier asks of the viewer, and has it do.

use std::path::PathBuf;
use std::sync::Arc;

use gpui::RenderImage;

use super::{Early, Pane, Viewer};
use crate::entries::EntryIx;

/// What is chosen for all the panes.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Look {
    pub(crate) fade: bool,
    pub(crate) sync_view: bool,
    pub(crate) sync_settings: bool,
    pub(crate) crop_margins: bool,
    pub(crate) split_wide: bool,
    pub(crate) side_by_side: bool,
}

/// The panes.
impl Viewer {
    pub(crate) fn panes(&self) -> &[Pane] {
        &self.panes
    }

    pub(crate) fn pane(&self, ix: usize) -> Option<&Pane> {
        self.panes.get(ix)
    }

    pub(crate) fn pane_mut(&mut self, ix: usize) -> Option<&mut Pane> {
        self.panes.get_mut(ix)
    }

    /// The panes on screen and those a smaller split took away.
    pub(crate) fn all_panes(&self) -> impl Iterator<Item = &Pane> {
        self.panes.iter().chain(self.set_aside.values().map(|a| &a.pane))
    }

    pub(crate) fn all_panes_mut(&mut self) -> impl Iterator<Item = &mut Pane> {
        self.panes.iter_mut().chain(self.set_aside.values_mut().map(|a| &mut a.pane))
    }

    /// The folders that the panes a smaller split took away are of.
    pub(crate) fn folders_set_aside(&self) -> impl Iterator<Item = PathBuf> {
        self.set_aside.values().filter_map(|a| a.folder().map(PathBuf::from))
    }

    /// Whether no pane shows a file or is to come back with one.
    pub(crate) fn is_bare(&self) -> bool {
        self.set_aside.is_empty() && self.panes.iter().all(|p| p.source.is_none())
    }

    /// How many panes the player shows, which is 1, 2 or 4.
    pub(crate) fn split(&self) -> usize {
        self.panes.len()
    }

    /// The number of the chosen pane.
    pub(crate) fn focused(&self) -> usize {
        self.focused
    }

    /// Chooses pane `i`, or the last one when `i` is past them.
    pub(crate) fn focus(&mut self, i: usize) {
        self.focused = i.min(self.panes.len().saturating_sub(1));
    }

    pub(crate) fn focused_pane(&self) -> &Pane {
        &self.panes[self.focused]
    }

    pub(crate) fn focused_pane_mut(&mut self) -> &mut Pane {
        &mut self.panes[self.focused]
    }

    /// The file the chosen pane shows.
    pub(crate) fn focused_item(&self) -> Option<EntryIx> {
        self.panes.get(self.focused).and_then(|p| p.current())
    }

    /// The first pane with nothing in it, among several.
    pub(crate) fn empty_pane(&self) -> Option<usize> {
        (self.split() > 1).then(|| self.panes.iter().position(|p| p.source.is_none())).flatten()
    }

    pub(crate) fn look(&self) -> Look {
        Look {
            fade: self.fade,
            sync_view: self.sync_view,
            sync_settings: self.sync_settings,
            crop_margins: self.crop_margins,
            split_wide: self.split_wide,
            side_by_side: self.split_side,
        }
    }
}

/// How the panes follow the files they show.
impl Viewer {
    /// Lets go of the pictures the panes have ready to step to, for the caller to drop.
    pub(crate) fn clear_ready(&mut self) -> Vec<Arc<RenderImage>> {
        self.panes.iter_mut().flat_map(Pane::clear_ready).collect()
    }

    /// Has the pictures compared go by the names their files have now.
    pub(crate) fn compared_were_renamed(&mut self, renamed: &[(PathBuf, PathBuf)]) {
        for p in self.all_panes_mut() {
            if let Some(compared) = p.compared_mut()
                && let Some((_, to)) = renamed.iter().find(|(from, _)| compared.is_of(from))
            {
                compared.path.clone_from(to);
            }
        }
    }

    /// Forgets the A and B marks of the videos whose file was written over, as `changed` says.
    /// One still being written may be the same video (see `follow_a_growing_file`).
    pub(crate) fn forget_loops_of(&mut self, changed: impl Fn(EntryIx) -> bool) {
        for p in self.panes.iter_mut().filter(|p| p.ab_off.is_some() && p.video_tail.is_none()) {
            let written_over = p.current().is_some_and(&changed);
            if written_over {
                p.forget_loop();
            }
        }
    }

    /// The panes whose details in the info panel are of a file that `changed`, which have none
    /// from now on.
    pub(crate) fn forget_info_of(&mut self, changed: impl Fn(EntryIx) -> bool) -> Vec<usize> {
        let stale = |p: &Pane| p.info.as_ref().is_some_and(|(i, _)| changed(*i));
        let stale: Vec<usize> = (0..self.panes.len()).filter(|&ix| stale(&self.panes[ix])).collect();
        for &ix in &stale {
            self.panes[ix].forget_info();
        }
        stale
    }
}

/// What goes on in the panes or lies over them.
impl Viewer {
    /// The pane that a file is picked for in the library.
    pub(crate) fn picking_for(&self) -> Option<usize> {
        self.picking_for
    }

    /// Whether that was asked for from the pane.
    pub(crate) fn pick_asked(&self) -> bool {
        self.pick_asked
    }

    /// The pane that a file opened from the library goes to.
    pub(crate) fn pane_to_fill(&self) -> usize {
        self.picking_for.unwrap_or(self.focused).min(self.panes.len() - 1)
    }

    pub(crate) fn has_pip(&self) -> bool {
        self.pip.is_some()
    }

    /// Takes the picture in picture's window, for the caller to close.
    pub(crate) fn take_pip(&mut self) -> Option<gpui::WindowHandle<crate::pip::PipView>> {
        self.pip.take()
    }

    pub(crate) fn has_loupe(&self) -> bool {
        self.loupe.is_some()
    }

    pub(crate) fn info_open(&self) -> bool {
        self.show_info
    }

    /// Whether the filmstrip or the row in an empty pane slides.
    #[cfg(feature = "devtools")]
    pub(crate) fn slides(&self) -> bool {
        self.strip.edge.0 != 0 || self.recent.as_ref().is_some_and(super::RecentRow::sliding)
    }

    /// Whether a picture is being enlarged in place of the system's way.
    #[cfg(feature = "devtools")]
    pub(crate) fn is_enlarging(&self) -> bool {
        self.crisping.is_some()
    }

    /// How many files and books the row in an empty pane has.
    pub(crate) fn row_len(&self) -> usize {
        self.recent.as_ref().map_or(0, |row| row.items.len())
    }

    pub(crate) fn early(&self) -> Option<&Early> {
        self.early.as_ref()
    }

    /// What the file opened next is compared as, which the caller sees to from now on.
    pub(crate) fn take_compared(&mut self) -> Option<crate::pane::Compared> {
        self.comparing.take()
    }

    /// Whether a file was hidden here that can be brought back.
    pub(crate) fn can_unhide(&self) -> bool {
        self.just_hidden.is_some()
    }

    /// Follows files that were renamed.
    pub(crate) fn hidden_was_renamed(&mut self, renamed: &[(PathBuf, PathBuf)]) {
        if let Some(hidden) = &mut self.just_hidden {
            hidden.renamed(renamed);
        }
    }

    /// Whether the blur is being chosen with its slider.
    pub(crate) fn drags_blur(&self) -> bool {
        self.controls.slider == Some(super::Slider::Blur)
    }

    pub(crate) fn leave_bar(&mut self) {
        self.controls.leave_bar();
    }

    pub(crate) fn let_go_of_interval(&mut self) -> bool {
        self.controls.interval.take().is_some()
    }

    /// Closes the stars and the volume of the panes `goes` picks.
    pub(crate) fn close_over_panes(&mut self, goes: impl Fn(usize) -> bool) {
        self.controls.stars.take_if(|ix| goes(*ix));
        self.controls.volume.take_if(|ix| goes(*ix));
    }

    /// Forgets what is under the pointer, as the panes change places.
    pub(crate) fn forget_pointer(&mut self) {
        self.controls.forget_pointer();
    }

    /// Pauses all that plays, also what a smaller split took away.
    pub(crate) fn pause_all(&mut self) {
        for p in &mut self.panes {
            p.pause();
        }
        for aside in self.set_aside.values_mut() {
            aside.pause();
        }
    }

    /// The pane loading or showing `generation`'s item, wherever it is now.
    pub(crate) fn pane_of(&self, generation: u64) -> Option<usize> {
        self.panes.iter().position(|p| p.generation == generation)
    }
}
