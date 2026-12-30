//! Folder colors, the seven Finder colors, several to a folder, shown in the
//! sidebar. On macOS they are the folder's Finder tags. On the other systems
//! rosier keeps them in its database.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::Result;

#[cfg(any(not(target_os = "macos"), test))]
mod database;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "macos", test))]
mod tag_list;

/// A folder color, numbered as Finder numbers its tag colors.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Color {
    Gray = 1,
    Green,
    Purple,
    Blue,
    Yellow,
    Red,
    Orange,
}

impl Color {
    /// In the order Finder lists them.
    pub const ALL: [Color; 7] =
        [Color::Red, Color::Orange, Color::Yellow, Color::Green, Color::Blue, Color::Purple, Color::Gray];

    /// The key of the message that names the color.
    pub fn label(self) -> &'static str {
        match self {
            Color::Gray => "color.gray",
            Color::Green => "color.green",
            Color::Purple => "color.purple",
            Color::Blue => "color.blue",
            Color::Yellow => "color.yellow",
            Color::Red => "color.red",
            Color::Orange => "color.orange",
        }
    }

    fn numbered(number: i64) -> Option<Color> {
        Color::ALL.into_iter().find(|&c| c as i64 == number)
    }
}

/// A change to a folder's colors.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    Put(Color),
    Take(Color),
    /// Takes the color off if the folder has it when the change is made, and
    /// puts it on if not. Picked twice before the first is saved, it ends where
    /// it started.
    Toggle(Color),
    TakeAll,
}

/// How many of a folder's colors the sidebar shows.
const SHOWN: usize = 3;

/// The colors the sidebar shows of `colors`: the last ones put on.
pub fn shown(colors: &[Color]) -> &[Color] {
    &colors[colors.len().saturating_sub(SHOWN)..]
}

/// The colors of each of `folders` whose colors could be read. Each color is
/// there once, in the order they were put on, and a folder without colors has
/// none.
///
/// `db` is rosier's database. Call it off the UI thread.
pub fn read(db: &Path, folders: &[PathBuf]) -> Result<HashMap<PathBuf, Vec<Color>>> {
    #[cfg(target_os = "macos")]
    {
        let _ = db;
        Ok(macos::read(folders))
    }
    #[cfg(not(target_os = "macos"))]
    database::read(&crate::db::open(db)?, folders)
}

/// Gives what makes `change` to the colors of the folder `dir`, to run off the
/// UI thread. Call this on the UI thread, where macOS names its tags.
pub fn change(db: &Path, dir: &Path, change: Change) -> impl FnOnce() -> Result<()> + Send + 'static {
    let (db, dir) = (db.to_path_buf(), dir.to_path_buf());
    #[cfg(target_os = "macos")]
    {
        let _ = db;
        let names = macos::tag_names();
        move || Ok(macos::change(&dir, change, &names)?)
    }
    #[cfg(not(target_os = "macos"))]
    move || database::change(&crate::db::open(&db)?, &dir, change)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_are_numbered_as_finder_numbers_them() {
        let numbers = [Color::Gray, Color::Green, Color::Purple, Color::Blue, Color::Yellow, Color::Red, Color::Orange];
        for (number, color) in (1..).zip(numbers) {
            assert_eq!(Color::numbered(number), Some(color));
            assert_eq!(color as i64, number);
        }
        assert_eq!((Color::numbered(0), Color::numbered(8)), (None, None));
    }

    #[test]
    fn the_sidebar_shows_the_last_three_colors() {
        use Color::{Blue, Green, Red, Yellow};
        assert_eq!(shown(&[Red, Green, Blue, Yellow]), [Green, Blue, Yellow]);
        assert_eq!(shown(&[Red, Green]), [Red, Green]);
        assert!(shown(&[]).is_empty());
    }
}
