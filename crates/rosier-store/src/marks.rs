//! Favorites, stars, tags and hidden files.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use super::Store;
use anyhow::Result;
use rusqlite::params;

use super::{bookmarks, crops, now, turns};
use rosier_core::{Favorites, ItemId, Stars};
use rosier_media::media::Entry;

/// The files the user has marked in any way.
pub struct Marked {
    pub(super) ids: HashSet<ItemId>,
    paths: HashSet<PathBuf>,
}

/// Those with stars, favorites, tags, hidden files, turns, bookmarks and
/// margins cropped.
pub fn marked(conn: &Store) -> Result<Marked> {
    let mut ids = hidden_items(conn)?;
    ids.extend(favorites(conn)?);
    ids.extend(ratings(conn)?.into_keys());
    ids.extend(tags(conn)?.into_values().flatten());
    let paths = turns(conn)?.into_keys().chain(bookmarks(conn)?.into_keys()).chain(crops(conn)?.into_keys()).collect();
    Ok(Marked { ids, paths })
}

const FAVORITES: &str = "favorites";

/// The built-in favorites playlist, created on first use.
fn favorites_id(conn: &Store) -> Result<i64> {
    conn.sql.execute("INSERT OR IGNORE INTO playlist (name, created) VALUES (?1, ?2)", params![FAVORITES, now()])?;
    Ok(conn.sql.query_row("SELECT id FROM playlist WHERE name = ?1", [FAVORITES], |r| r.get(0))?)
}

/// Item ids in the favorites playlist, in the order they were added.
pub fn favorites(conn: &Store) -> Result<Favorites> {
    // Without the playlist there are none. It is not created here, as a read may not write.
    let mut st = conn.sql.prepare(
        "SELECT item_id FROM playlist_item WHERE playlist_id = (SELECT id FROM playlist WHERE name = ?1)
         ORDER BY position",
    )?;
    let rows = st.query_map([FAVORITES], |r| r.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn set_favorite(conn: &Store, item_id: ItemId, on: bool) -> Result<()> {
    super::revisions::change(conn, item_id, rosier_core::MarkKind::Favorite, || {
        let id = favorites_id(conn)?;
        if on {
            conn.sql.execute(
                "INSERT OR IGNORE INTO playlist_item (playlist_id, item_id, position)
             VALUES (?1, ?2, (SELECT COALESCE(MAX(position), 0) + 1 FROM playlist_item WHERE playlist_id = ?1))",
                params![id, item_id],
            )?;
        } else {
            conn.sql
                .execute("DELETE FROM playlist_item WHERE playlist_id = ?1 AND item_id = ?2", params![id, item_id])?;
        }
        Ok(())
    })
}

/// Stars of every rated file, by item id.
pub fn ratings(conn: &Store) -> Result<HashMap<ItemId, u8>> {
    let mut st = conn.sql.prepare("SELECT item_id, stars FROM rating")?;
    let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Gives a file 1 to 5 stars. 0 takes its rating away.
pub fn set_rating(conn: &Store, item_id: ItemId, stars: u8) -> Result<()> {
    super::revisions::change(conn, item_id, rosier_core::MarkKind::Stars, || {
        if stars == 0 {
            conn.sql.execute("DELETE FROM rating WHERE item_id = ?1", [item_id])?;
        } else {
            conn.sql.execute(
                "INSERT INTO rating (item_id, stars) VALUES (?1, ?2)
             ON CONFLICT(item_id) DO UPDATE SET stars = excluded.stars",
                params![item_id, Stars::new(stars).value()],
            )?;
        }
        Ok(())
    })
}

/// The names of the tags made in private mode, by whichever rosier.
pub fn private_tags(conn: &Store) -> Result<HashSet<String>> {
    let mut st = conn.sql.prepare("SELECT name FROM tag WHERE private")?;
    let names = st.query_map([], |r| r.get(0))?;
    Ok(names.collect::<Result<_, _>>()?)
}

/// The files of every tag, by its name.
pub fn tags(conn: &Store) -> Result<HashMap<String, HashSet<ItemId>>> {
    let mut st = conn.sql.prepare("SELECT name, item_id FROM tag LEFT JOIN item_tag ON tag = name")?;
    let mut all: HashMap<String, HashSet<ItemId>> = HashMap::new();
    for row in st.query_map([], |r| Ok((r.get(0)?, r.get::<_, Option<i64>>(1)?)))? {
        let (name, id) = row?;
        all.entry(name).or_default().extend(id);
    }
    Ok(all)
}

/// Makes `change` to the tags.
pub fn change_tags(conn: &Store, change: &rosier_core::TagChange) -> Result<()> {
    use rosier_core::TagChange as Change;
    let new = |name: &str, private: bool| {
        conn.sql
            .prepare_cached("INSERT OR IGNORE INTO tag (name, private) VALUES (?1, ?2)")?
            .execute(params![name, private])
    };
    match change {
        Change::New { name, private } => {
            new(name, *private)?;
            // Made in private mode by another rosier, it is there for this one from now on.
            if !private {
                conn.sql.execute("UPDATE tag SET private = 0 WHERE name = ?1", [name])?;
            }
        }
        Change::Delete(name) => _ = conn.sql.execute("DELETE FROM tag WHERE name = ?1", [name])?,
        Change::Rename { from, to } => {
            // Onto another one, its files are added to that one's.
            conn.sql.execute_batch("SAVEPOINT rename_tag")?;
            let done =
                conn.sql.execute("UPDATE OR IGNORE tag SET name = ?2 WHERE name = ?1", [from, to]).and_then(|n| {
                    if n == 0 {
                        let more = "INSERT OR IGNORE INTO item_tag (item_id, tag) SELECT item_id, ?2 FROM item_tag
                                WHERE tag = ?1 AND EXISTS (SELECT 1 FROM tag WHERE name = ?2)";
                        conn.sql.execute(more, [from, to])?;
                        conn.sql.execute("DELETE FROM tag WHERE name = ?1", [from])?;
                    }
                    Ok(())
                });
            let end = if done.is_ok() { "RELEASE" } else { "ROLLBACK TO rename_tag; RELEASE" };
            conn.sql.execute_batch(&format!("{end} rename_tag"))?;
            done?;
        }
        Change::Put { id, name, on: true } => {
            new(name, false)?;
            // Not where the file went from the library meanwhile.
            let put = "INSERT OR IGNORE INTO item_tag (item_id, tag) SELECT id, ?2 FROM item WHERE id = ?1";
            conn.sql.prepare_cached(put)?.execute(params![id, name])?;
        }
        Change::Put { id, name, on: false } => {
            conn.sql
                .prepare_cached("DELETE FROM item_tag WHERE item_id = ?1 AND tag = ?2")?
                .execute(params![id, name])?;
        }
    }
    Ok(())
}

/// Deletes the tag `name`, made in private mode, if no file has it once the mode's own files are
/// gone. One on a file of the library is as any other from now on. One only on files of the
/// private folders of another rosier stays private, and goes with them.
pub fn forget_private_tag(conn: &Store, name: &str) -> Result<()> {
    let unused = "DELETE FROM tag WHERE name = ?1 AND private AND NOT EXISTS (SELECT 1 FROM item_tag WHERE tag = name)";
    conn.sql.execute(unused, [name])?;
    let kept = "UPDATE tag SET private = 0 WHERE name = ?1 AND EXISTS (
                    SELECT 1 FROM item_tag JOIN item ON item.id = item_tag.item_id JOIN source ON source.id = item.source_id
                    WHERE item_tag.tag = ?1 AND source.private = 0)";
    conn.sql.execute(kept, [name])?;
    Ok(())
}

/// As `forget_private_tag` for all of them, while no other rosier runs.
pub(super) fn forget_private_tags(conn: &Store) -> Result<()> {
    conn.sql.execute_batch(
        "DELETE FROM tag WHERE private AND NOT EXISTS (SELECT 1 FROM item_tag WHERE tag = name);
         UPDATE tag SET private = 0 WHERE private;",
    )?;
    Ok(())
}

/// Item ids of the files hidden one by one.
pub fn hidden_items(conn: &Store) -> Result<HashSet<ItemId>> {
    let mut st = conn.sql.prepare("SELECT item_id FROM hidden_item")?;
    let rows = st.query_map([], |r| r.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn set_hidden_item(conn: &Store, item_id: ItemId, hidden: bool) -> Result<()> {
    if hidden {
        conn.sql.execute("INSERT OR IGNORE INTO hidden_item (item_id) VALUES (?1)", [item_id])?;
    } else {
        conn.sql.execute("DELETE FROM hidden_item WHERE item_id = ?1", [item_id])?;
    }
    Ok(())
}

impl Marked {
    /// A set of marked files identified by number alone.
    pub fn of(ids: &[i64]) -> Self {
        Self { ids: ids.iter().copied().collect(), paths: HashSet::new() }
    }

    pub fn has(&self, e: &Entry) -> bool {
        self.ids.contains(&e.id) || self.paths.contains(&e.path)
    }
}
