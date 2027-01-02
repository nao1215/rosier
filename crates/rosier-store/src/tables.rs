//! Every table rosier keeps, and what each holds. What a rename, an edited file or a folder
//! added in private mode does to a table is read from here, and a test holds the list to
//! the tables a database really has.

/// What a table holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Holds {
    /// The folders and files of the library, and what the index knows about them.
    Index,
    /// What was read from a file: when it was taken, its shape, its prompt.
    Read,
    /// How far and where a file was watched or read.
    Place,
    /// What the user set for a file by its id.
    Mark,
    /// What the user set for a file by its path. `stays_with_the_name` when a new file under a
    /// deleted one's name takes it, as the way to read a book does.
    MarkByPath { stays_with_the_name: bool },
    /// What the user made under a name of its own: tags, searches, lists, boards, colors.
    Made,
    /// What was opened last.
    History,
    /// What a `MarkByPath` table had for a folder now added in private mode, put back after it.
    /// Made only when such a folder is added.
    PutBy,
}

/// How a table's rows are found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Key {
    Id,
    Path,
    Name,
    /// One row, or rows of another table's.
    Other,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Table {
    pub name: &'static str,
    pub holds: Holds,
    pub key: Key,
}

const fn table(name: &'static str, holds: Holds, key: Key) -> Table {
    Table { name, holds, key }
}

const BY_NAME: Holds = Holds::MarkByPath { stays_with_the_name: true };
const OF_THE_FILE: Holds = Holds::MarkByPath { stays_with_the_name: false };

/// Every table, but those SQLite keeps for itself.
pub(crate) const TABLES: [Table; 41] = [
    table("server_owner", Holds::Made, Key::Other),
    table("server_session", Holds::Made, Key::Other),
    table("server_recovery", Holds::Made, Key::Other),
    table("server_audit", Holds::Made, Key::Other),
    table("library", Holds::Index, Key::Other),
    table("source", Holds::Index, Key::Path),
    table("item", Holds::Index, Key::Path),
    table("last_gone", Holds::Index, Key::Other),
    table("last_source_gone", Holds::Index, Key::Other),
    table("case_renames", Holds::Index, Key::Other),
    table("excluded", Holds::Index, Key::Path),
    table("drive", Holds::Index, Key::Path),
    table("kept_folder", Holds::Index, Key::Path),
    table("hidden_item", Holds::Mark, Key::Id),
    table("mark_revision", Holds::Mark, Key::Id),
    table("rating", Holds::Mark, Key::Id),
    table("item_tag", Holds::Mark, Key::Id),
    table("playlist_item", Holds::Mark, Key::Id),
    table("taken", Holds::Read, Key::Id),
    table("shape", Holds::Read, Key::Id),
    table("prompt", Holds::Read, Key::Id),
    table("watch", Holds::Place, Key::Id),
    table("heat", Holds::Place, Key::Id),
    table("ab_loop", Holds::Place, Key::Id),
    table("turn", OF_THE_FILE, Key::Path),
    table("bookmark", OF_THE_FILE, Key::Path),
    table("book_layout", BY_NAME, Key::Path),
    table("book_shift", BY_NAME, Key::Path),
    table("book_crop", OF_THE_FILE, Key::Path),
    table("folder_color", Holds::Made, Key::Path),
    table("board", Holds::Made, Key::Other),
    table("board_item", Holds::Made, Key::Path),
    table("tag", Holds::Made, Key::Name),
    table("search", Holds::Made, Key::Name),
    table("playlist", Holds::Made, Key::Other),
    table("recent", Holds::History, Key::Path),
    table("public_turn", Holds::PutBy, Key::Path),
    table("public_bookmark", Holds::PutBy, Key::Path),
    table("public_book_layout", Holds::PutBy, Key::Path),
    table("public_book_shift", Holds::PutBy, Key::Path),
    table("public_book_crop", Holds::PutBy, Key::Path),
];

fn names(keep: impl Fn(&Table) -> bool) -> impl Iterator<Item = &'static str> {
    TABLES.into_iter().filter(move |t| keep(t)).map(|t| t.name)
}

/// What the user set for a file by its path. A renamed file takes it along, and a folder
/// added in private mode leaves none of it.
pub(crate) fn by_path() -> impl Iterator<Item = &'static str> {
    names(|t| matches!(t.holds, Holds::MarkByPath { .. }))
}

/// Those of `by_path` that a new file under a deleted one's name starts without.
pub(crate) fn of_the_file() -> impl Iterator<Item = &'static str> {
    names(|t| t.holds == OF_THE_FILE)
}

/// What is kept by a file's id and was read from it, or is a place in it.
pub(crate) fn of_the_content() -> impl Iterator<Item = &'static str> {
    names(|t| t.key == Key::Id && matches!(t.holds, Holds::Read | Holds::Place))
}

/// Everything else kept by a path, which a folder renamed in case takes along.
pub(crate) fn other_paths() -> impl Iterator<Item = &'static str> {
    names(|t| t.key == Key::Path && !matches!(t.holds, Holds::MarkByPath { .. } | Holds::PutBy))
}

/// The table a `MarkByPath` one keeps what it had in, while a folder is in private mode.
pub(crate) fn put_by(table: &str) -> String {
    format!("public_{table}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lists_read_from_the_tables_are_the_ones_written_by_hand_before() {
        let v = |i: &mut dyn Iterator<Item = &'static str>| i.collect::<Vec<_>>();
        assert_eq!(v(&mut by_path()), ["turn", "bookmark", "book_layout", "book_shift", "book_crop"]);
        assert_eq!(v(&mut of_the_file()), ["turn", "bookmark", "book_crop"]);
        assert_eq!(v(&mut of_the_content()), ["taken", "shape", "prompt", "watch", "heat", "ab_loop"]);
        let mut paths = v(&mut other_paths());
        paths.sort_unstable();
        let mut before = ["source", "item", "board_item", "excluded", "kept_folder", "drive", "folder_color", "recent"];
        before.sort_unstable();
        assert_eq!(paths, before);
    }

    #[test]
    fn each_table_put_by_has_the_one_it_keeps() {
        for t in TABLES.iter().filter(|t| matches!(t.holds, Holds::MarkByPath { .. })) {
            assert!(TABLES.iter().any(|p| p.holds == Holds::PutBy && p.name == put_by(t.name)), "{}", t.name);
        }
        assert_eq!(TABLES.iter().filter(|t| t.holds == Holds::PutBy).count(), by_path().count());
    }
}
