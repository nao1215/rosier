//! What an empty pane offers to open.

use super::Rosier;
use crate::browser::Browser;
use crate::library::Library;
use crate::navigation::Navigation;
use crate::pictures::Pictures;
use crate::prefs::Chosen;
use crate::viewer::Viewer;
use crate::window::MainWindow;

/// The folders and books opened last, as an empty pane offers them. It reads the library and draws
/// their small pictures.
pub(crate) struct Offers<'a> {
    pub(crate) nav: &'a Navigation,
    pub(crate) lib: &'a Library,
    pub(crate) settings: &'a Chosen,
    pub(crate) pictures: &'a Pictures,
    pub(crate) window: &'a MainWindow,
    pub(crate) browser: &'a mut Browser,
    pub(crate) viewer: &'a mut Viewer,
}

impl Rosier {
    pub(crate) fn offers(&mut self) -> Offers<'_> {
        Offers {
            nav: &self.nav,
            lib: &self.lib,
            settings: &self.settings,
            pictures: &self.pictures,
            window: &self.window,
            browser: &mut self.browser,
            viewer: &mut self.viewer,
        }
    }
}
