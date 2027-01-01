//! What keeps the lists that the panes go through as the library has them.

use super::Rosier;
use crate::browser::Browser;
use crate::home::Home;
use crate::ingest::Ingest;
use crate::library::Library;
use crate::navigation::Navigation;
use crate::prefs::Chosen;
use crate::record::Record;
use crate::tagging::Tagging;
use crate::undo::Undo;
use crate::viewer::Viewer;

/// Keeps the lists that the panes go through as the library has them. It borrows the two that list
/// files and what the library is read with.
pub(crate) struct Queues<'a> {
    pub(crate) nav: &'a Navigation,
    pub(crate) lib: &'a mut Library,
    pub(crate) settings: &'a Chosen,
    pub(crate) record: &'a mut Record,
    pub(crate) ingest: &'a mut Ingest,
    pub(crate) home: &'a Home,
    pub(crate) tagging: &'a mut Tagging,
    pub(crate) undo: &'a mut Undo,
    pub(crate) browser: &'a mut Browser,
    pub(crate) viewer: &'a mut Viewer,
}

impl Rosier {
    pub(crate) fn queues(&mut self) -> Queues<'_> {
        Queues {
            nav: &self.nav,
            lib: &mut self.lib,
            settings: &self.settings,
            record: &mut self.record,
            ingest: &mut self.ingest,
            home: &self.home,
            tagging: &mut self.tagging,
            undo: &mut self.undo,
            browser: &mut self.browser,
            viewer: &mut self.viewer,
        }
    }
}
