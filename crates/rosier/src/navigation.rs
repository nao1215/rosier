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

    /// Shows `screen`. Only `Screens::go` calls it, and does what the way there needs.
    pub(crate) fn go(&mut self, screen: Screen) -> Went {
        let left_player = self.in_player() && screen != Screen::Split;
        self.screen = screen;
        Went { left_player }
    }

    /// Shows `screen` and nothing else, for a test to start from it.
    #[cfg(test)]
    pub(crate) fn set(&mut self, screen: Screen) {
        self.screen = screen;
    }
}

/// Where the window goes, each way with its own name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum To {
    /// Back to the library as Esc goes: the first screen when it has no folder yet.
    Back,
    /// The grid, for a folder that shows whatever the library holds.
    Browse,
    /// The library beside picture in picture, whose panes play on.
    BesidePip,
    /// The first screen, to add folders.
    FirstRun,
    /// The panes.
    Player(Enter),
}

/// How the panes come on the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Enter {
    /// Back to them, every pane going on where it was. A lock keeps the videos paused.
    Back { locked: bool },
    /// For a file opened in one of them, which the opener loads.
    Opening,
    /// As the last session left them.
    Restored,
}

/// What a change of screen did, for `Screens::go` to finish.
#[must_use]
pub(crate) struct Went {
    /// The panes went off the screen.
    pub(crate) left_player: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_screen_at_a_time() {
        let mut nav = Navigation::default();
        assert!(nav.in_library() && !nav.in_player() && !nav.onboarding());
        assert!(!nav.go(Screen::Split).left_player);
        assert!(nav.in_player() && !nav.in_library());
        assert!(nav.go(Screen::Onboarding).left_player);
        assert_eq!((nav.screen(), nav.onboarding()), (Screen::Onboarding, true));
        assert!(!nav.go(Screen::Browse).left_player, "the player was not on the screen");
    }
}
