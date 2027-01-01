//! Which screen the window shows: the first run, the library or the panes.

/// What the window shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Screen {
    /// First run: pick the folders.
    Onboarding,
    /// The library: the sidebar and the grid.
    Browse,
    /// The panes that play what was opened.
    Split,
}

/// The screen the window shows, and the one place that says so.
#[derive(Debug)]
pub(crate) struct Navigation {
    screen: Screen,
}

impl Default for Navigation {
    fn default() -> Self {
        Self { screen: Screen::Browse }
    }
}

impl Navigation {
    pub(crate) fn screen(&self) -> Screen {
        self.screen
    }

    /// Whether the panes are on the screen, not the library.
    pub(crate) fn in_player(&self) -> bool {
        self.screen == Screen::Split
    }

    /// Whether the library is on the screen.
    pub(crate) fn in_library(&self) -> bool {
        self.screen == Screen::Browse
    }

    /// Whether the window asks for the first folders.
    pub(crate) fn onboarding(&self) -> bool {
        self.screen == Screen::Onboarding
    }

    pub(crate) fn set(&mut self, screen: Screen) {
        self.screen = screen;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_screen_at_a_time() {
        let mut nav = Navigation::default();
        assert!(nav.in_library() && !nav.in_player() && !nav.onboarding());
        nav.set(Screen::Split);
        assert!(nav.in_player() && !nav.in_library());
        nav.set(Screen::Onboarding);
        assert_eq!((nav.screen(), nav.onboarding()), (Screen::Onboarding, true));
    }
}
