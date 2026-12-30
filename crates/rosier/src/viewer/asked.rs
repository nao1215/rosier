//! What the rest of rosier asks of the viewer, and has it do.

use std::path::PathBuf;

use super::{Early, Pane, Viewer};
use crate::entries::EntryIx;
use crate::library::Library;
use crate::pane::Pages;
use crate::viewer::follow::Seat;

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
    pub(crate) fn look(&self) -> Look {
        Look {
            fade: self.fade,
            sync_view: self.panes.sync_view,
            sync_settings: self.panes.sync_settings,
            crop_margins: self.books.crop_margins,
            split_wide: self.books.split_wide,
            side_by_side: self.panes.split_side,
        }
    }
}

impl crate::viewer::panes::Panes {
    /// What pane `ix` has on screen, as `lib` knows it. None when there is no such pane.
    pub(crate) fn pages<'a>(&'a self, lib: &'a Library, ix: usize) -> Option<Pages<'a>> {
        self.list.get(ix).map(|p| p.pages(lib))
    }

    /// Whether pane `ix` scrolls its pages as one column.
    pub(crate) fn in_column(&self, lib: &Library, ix: usize) -> bool {
        self.pages(lib, ix).and_then(|p| p.column().at()).is_some()
    }

    /// The panes on screen and those a smaller split took away.
    pub(crate) fn seats(&self) -> impl Iterator<Item = (Seat, &Pane)> {
        let aside = self.set_aside.iter().map(|(key, a)| (Seat::Aside(*key), &a.pane));
        self.list.iter().enumerate().map(|(ix, p)| (Seat::Shown(ix), p)).chain(aside)
    }

    pub(crate) fn seats_mut(&mut self) -> impl Iterator<Item = (Seat, &mut Pane)> {
        let aside = self.set_aside.iter_mut().map(|(key, a)| (Seat::Aside(*key), &mut a.pane));
        self.list.iter_mut().enumerate().map(|(ix, p)| (Seat::Shown(ix), p)).chain(aside)
    }

    pub(crate) fn all(&self) -> impl Iterator<Item = &Pane> {
        self.seats().map(|(_, p)| p)
    }

    pub(crate) fn all_mut(&mut self) -> impl Iterator<Item = &mut Pane> {
        self.seats_mut().map(|(_, p)| p)
    }

    /// The folders that the panes a smaller split took away are of.
    pub(crate) fn folders_set_aside(&self) -> impl Iterator<Item = PathBuf> {
        self.set_aside.values().filter_map(|a| a.folder().map(PathBuf::from))
    }

    /// Whether no pane shows a file or is to come back with one.
    pub(crate) fn is_bare(&self) -> bool {
        self.set_aside.is_empty() && self.list.iter().all(|p| p.source.is_none())
    }

    /// The number of the chosen pane.
    pub(crate) fn focused(&self) -> usize {
        self.focused
    }

    /// Chooses pane `i`, or the last one when `i` is past them.
    pub(crate) fn focus(&mut self, i: usize) {
        self.focused = i.min(self.list.len().saturating_sub(1));
    }

    pub(crate) fn focused_pane(&self) -> &Pane {
        &self.list[self.focused]
    }

    pub(crate) fn focused_pane_mut(&mut self) -> &mut Pane {
        &mut self.list[self.focused]
    }

    /// The file the chosen pane shows.
    pub(crate) fn focused_item(&self) -> Option<EntryIx> {
        self.list.get(self.focused).and_then(|p| p.current())
    }

    /// The first pane with nothing in it, among several.
    pub(crate) fn first_empty(&self) -> Option<usize> {
        (self.list.len() > 1).then(|| self.list.iter().position(|p| p.source.is_none())).flatten()
    }
}

/// How the panes follow the files they show.
impl crate::viewer::panes::Panes {
    /// Has the pictures compared go by the names their files have now.
    pub(crate) fn compared_were_renamed(&mut self, renamed: &[(PathBuf, PathBuf)]) {
        for p in self.all_mut() {
            if let Some(compared) = p.reading_mut().compared_mut()
                && let Some((_, to)) = renamed.iter().find(|(from, _)| compared.is_of(from))
            {
                compared.path.clone_from(to);
            }
        }
    }

    /// Forgets the A and B marks of the videos whose file was written over, as `changed` says.
    /// One still being written may be the same video (see `follow_a_growing_file`).
    pub(crate) fn forget_loops_of(&mut self, changed: impl Fn(EntryIx) -> bool) {
        for p in self.list.iter_mut().filter(|p| p.play.ab_off.is_some() && p.play.video_tail.is_none()) {
            let written_over = p.current().is_some_and(&changed);
            if written_over {
                p.play_mut().forget_ab_marks();
            }
        }
    }

    /// The panes whose details in the info panel are of a file that `changed`, which have none
    /// from now on.
    pub(crate) fn forget_info_of(&mut self, changed: impl Fn(EntryIx) -> bool) -> Vec<usize> {
        let stale = |p: &Pane| p.info.as_ref().is_some_and(|(i, _)| changed(*i));
        let stale: Vec<usize> = (0..self.list.len()).filter(|&ix| stale(&self.list[ix])).collect();
        for &ix in &stale {
            self.list[ix].forget_info();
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
        self.picking_for.unwrap_or(self.panes.focused).min(self.panes.len() - 1)
    }

    /// Whether the filmstrip or the row in an empty pane slides.
    #[cfg(feature = "devtools")]
    pub(crate) fn slides(&self) -> bool {
        self.strip.edge.0 != 0 || self.recent.row.as_ref().is_some_and(super::RecentRow::sliding)
    }

    /// Whether a picture is being enlarged in place of the system's way.
    #[cfg(feature = "devtools")]
    pub(crate) fn is_enlarging(&self) -> bool {
        self.crisping.is_some()
    }

    pub(crate) fn early(&self) -> Option<&Early> {
        self.early.as_ref()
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
}

impl crate::viewer::panes::Panes {
    /// Pauses all that plays, also what a smaller split took away.
    pub(crate) fn pause_all(&mut self) {
        for p in &mut self.list {
            p.play_mut().pause();
        }
        for aside in self.set_aside.values_mut() {
            aside.pause();
        }
    }

    /// The pane loading or showing `generation`'s item, wherever it is now.
    pub(crate) fn pane_of(&self, generation: u64) -> Option<usize> {
        self.list.iter().position(|p| p.generation == generation)
    }
}
