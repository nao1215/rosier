//! The list of tags that is open over tiles or a pane, the menu of a tag and the name being
//! written. The library screen and the viewer both have them.

use gpui::{Entity, Pixels, Point};

use crate::app::Base;
use crate::search::SearchInput;

/// What the name that is written is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Writes {
    /// A new tag for the tiles chosen.
    ForChosen,
    /// A new one that no file has yet.
    New,
    Rename(String),
}

/// The menu of a tag in the sidebar.
pub(crate) struct TagMenu {
    pub name: String,
    pub at: Point<Pixels>,
    pub cursor: Option<usize>,
    /// "Delete" was chosen once, and asks again.
    pub sure: bool,
}

impl TagMenu {
    pub(crate) const RENAME: usize = 0;
    pub(crate) const DELETE: usize = 1;
}

/// What the open list of tags is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum TagsOf {
    /// The tiles chosen.
    Tiles,
    /// The file that pane shows.
    Pane(usize, std::path::PathBuf),
}

/// What of the tags is open on screen.
#[derive(Default)]
pub(crate) struct Tagging {
    /// The list of tags is open, for these files.
    pub open: Option<TagsOf>,
    pub cursor: Option<usize>,
    pub writing: Option<(Writes, Entity<SearchInput>)>,
    pub menu: Option<TagMenu>,
    /// The tag whose × was clicked once, and asks again.
    pub sure: Option<String>,
    /// Every tag for the sidebar, with how many files it lists. None is any tag.
    pub counts: Vec<(Option<String>, usize)>,
    pub scroll: gpui::ScrollHandle,
    /// The video that came to its end while its tags were open, by its generation. It goes
    /// on to the next once they close, unless it plays again.
    pub ended: Option<u64>,
    /// The star under the pointer among those for the tiles chosen.
    pub star_over: Option<u8>,
}

impl Tagging {
    pub(crate) fn close_list(&mut self) {
        (self.open, self.cursor) = (None, None);
    }

    /// Takes note that the pointer came on star `n` or left it.
    pub(crate) fn over_star(&mut self, n: u8, on: bool) {
        if on {
            self.star_over = Some(n);
        } else {
            self.star_over.take_if(|at| *at == n);
        }
    }

    /// Closes the menus. A name that is written in the sidebar is none.
    pub(crate) fn close(&mut self) {
        (self.open, self.cursor, self.menu, self.sure) = (None, None, None, None);
        self.writing.take_if(|(what, _)| *what == Writes::ForChosen);
    }

    /// Whether the tags for the file of pane `ix` are open.
    pub(crate) fn open_for_pane(&self, ix: usize) -> bool {
        matches!(&self.open, Some(TagsOf::Pane(at, _)) if *at == ix)
    }

    /// Whether the list of tags or the menu of one is open.
    pub(crate) fn is_open(&self) -> bool {
        self.open.is_some() || self.menu.is_some()
    }

    /// The pane whose tags are open.
    pub(crate) fn pane(&self) -> Option<usize> {
        match self.open {
            Some(TagsOf::Pane(ix, _)) => Some(ix),
            _ => None,
        }
    }

    /// Notes that the video `generation` ended under its open tags. The next one waits for them.
    pub(crate) fn ended_under(&mut self, generation: u64) {
        self.ended = Some(generation);
    }

    /// Notes that the video `generation` plays on.
    pub(crate) fn plays_on(&mut self, generation: u64) {
        self.ended.take_if(|ended| *ended == generation);
    }

    /// The video that ended under its tags, once those are closed.
    pub(crate) fn take_ended(&mut self) -> Option<u64> {
        self.ended.take_if(|_| self.open.is_none())
    }
}

impl Base {
    /// Closes the open list of tags, whatever was begun in it. A name half written gives the
    /// keys back.
    pub(crate) fn drop_tag_list(&mut self) {
        if matches!(self.tagging.writing, Some((Writes::ForChosen, _))) {
            self.window.give_keys_back();
        }
        self.tagging.close();
    }

    /// Closes all that is open of the tags, a name written in the sidebar too.
    pub(crate) fn drop_tags(&mut self) {
        self.drop_tag_list();
        if self.tagging.writing.take().is_some() {
            self.window.give_keys_back();
        }
    }
}
