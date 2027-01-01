//! Favorites, stars, tags, kept searches and hidden files.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use anyhow::Result;
use rusqlite::{Connection, params};

use super::{bookmarks, crops, now, turns};
use rosier_media::media::Entry;

/// The files the user has marked in any way.
pub struct Marked {
    pub(super) ids: HashSet<i64>,
    paths: HashSet<PathBuf>,
}

/// Those with stars, favorites, tags, hidden files, turns, bookmarks and
/// margins cropped.
pub fn marked(conn: &Connection) -> Result<Marked> {
    let mut ids = hidden_items(conn)?;
    ids.extend(favorites(conn)?);
    ids.extend(ratings(conn)?.into_keys());
    ids.extend(tags(conn)?.into_values().flatten());
    let paths = turns(conn)?.into_keys().chain(bookmarks(conn)?.into_keys()).chain(crops(conn)?.into_keys()).collect();
    Ok(Marked { ids, paths })
}

const FAVORITES: &str = "favorites";

/// The built-in favorites playlist, created on first use.
fn favorites_id(conn: &Connection) -> Result<i64> {
    conn.execute("INSERT OR IGNORE INTO playlist (name, created) VALUES (?1, ?2)", params![FAVORITES, now()])?;
    Ok(conn.query_row("SELECT id FROM playlist WHERE name = ?1", [FAVORITES], |r| r.get(0))?)
}

/// Item ids in the favorites playlist, in the order they were added.
pub fn favorites(conn: &Connection) -> Result<Vec<i64>> {
    // Without the playlist there are none. It is not created here, as a read may not write.
    let mut st = conn.prepare(
        "SELECT item_id FROM playlist_item WHERE playlist_id = (SELECT id FROM playlist WHERE name = ?1)
         ORDER BY position",
    )?;
    let rows = st.query_map([FAVORITES], |r| r.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn set_favorite(conn: &Connection, item_id: i64, on: bool) -> Result<()> {
    let id = favorites_id(conn)?;
    if on {
        conn.execute(
            "INSERT OR IGNORE INTO playlist_item (playlist_id, item_id, position)
             VALUES (?1, ?2, (SELECT COALESCE(MAX(position), 0) + 1 FROM playlist_item WHERE playlist_id = ?1))",
            params![id, item_id],
        )?;
    } else {
        conn.execute("DELETE FROM playlist_item WHERE playlist_id = ?1 AND item_id = ?2", params![id, item_id])?;
    }
    Ok(())
}

/// Stars of every rated file, by item id.
pub fn ratings(conn: &Connection) -> Result<HashMap<i64, u8>> {
    let mut st = conn.prepare("SELECT item_id, stars FROM rating")?;
    let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Gives a file 1 to 5 stars. 0 takes its rating away.
pub fn set_rating(conn: &Connection, item_id: i64, stars: u8) -> Result<()> {
    if stars == 0 {
        conn.execute("DELETE FROM rating WHERE item_id = ?1", [item_id])?;
    } else {
        conn.execute(
            "INSERT INTO rating (item_id, stars) VALUES (?1, ?2)
             ON CONFLICT(item_id) DO UPDATE SET stars = excluded.stars",
            params![item_id, stars.min(5)],
        )?;
    }
    Ok(())
}

/// The names of the tags made in private mode, by whichever rosier.
pub fn private_tags(conn: &Connection) -> Result<HashSet<String>> {
    let mut st = conn.prepare("SELECT name FROM tag WHERE private")?;
    let names = st.query_map([], |r| r.get(0))?;
    Ok(names.collect::<Result<_, _>>()?)
}

/// The files of every tag, by its name.
pub fn tags(conn: &Connection) -> Result<HashMap<String, HashSet<i64>>> {
    let mut st = conn.prepare("SELECT name, item_id FROM tag LEFT JOIN item_tag ON tag = name")?;
    let mut all: HashMap<String, HashSet<i64>> = HashMap::new();
    for row in st.query_map([], |r| Ok((r.get(0)?, r.get::<_, Option<i64>>(1)?)))? {
        let (name, id) = row?;
        all.entry(name).or_default().extend(id);
    }
    Ok(all)
}

/// Makes `change` to the tags.
pub fn change_tags(conn: &Connection, change: &crate::tags::Change) -> Result<()> {
    use crate::tags::Change;
    let new = |name: &str, private: bool| {
        conn.prepare_cached("INSERT OR IGNORE INTO tag (name, private) VALUES (?1, ?2)")?
            .execute(params![name, private])
    };
    match change {
        Change::New { name, private } => {
            new(name, *private)?;
            // Made in private mode by another rosier, it is there for this one from now on.
            if !private {
                conn.execute("UPDATE tag SET private = 0 WHERE name = ?1", [name])?;
            }
        }
        Change::Delete(name) => _ = conn.execute("DELETE FROM tag WHERE name = ?1", [name])?,
        Change::Rename { from, to } => {
            // Onto another one, its files are added to that one's.
            conn.execute_batch("SAVEPOINT rename_tag")?;
            let done = conn.execute("UPDATE OR IGNORE tag SET name = ?2 WHERE name = ?1", [from, to]).and_then(|n| {
                if n == 0 {
                    let more = "INSERT OR IGNORE INTO item_tag (item_id, tag) SELECT item_id, ?2 FROM item_tag
                                WHERE tag = ?1 AND EXISTS (SELECT 1 FROM tag WHERE name = ?2)";
                    conn.execute(more, [from, to])?;
                    conn.execute("DELETE FROM tag WHERE name = ?1", [from])?;
                }
                Ok(())
            });
            let end = if done.is_ok() { "RELEASE" } else { "ROLLBACK TO rename_tag; RELEASE" };
            conn.execute_batch(&format!("{end} rename_tag"))?;
            done?;
        }
        Change::Put { id, name, on: true } => {
            new(name, false)?;
            // Not where the file went from the library meanwhile.
            let put = "INSERT OR IGNORE INTO item_tag (item_id, tag) SELECT id, ?2 FROM item WHERE id = ?1";
            conn.prepare_cached(put)?.execute(params![id, name])?;
        }
        Change::Put { id, name, on: false } => {
            conn.prepare_cached("DELETE FROM item_tag WHERE item_id = ?1 AND tag = ?2")?.execute(params![id, name])?;
        }
    }
    Ok(())
}

/// The searches kept under a name. One with a filter this rosier does not know is left out.
pub fn searches(conn: &Connection) -> Result<Vec<crate::saved::Search>> {
    use crate::filters::{KindFilter, Orientation};
    let mut st = conn.prepare("SELECT name, text, kind, orientation, used FROM search")?;
    let rows = st.query_map([], |r| {
        let kinds = [KindFilter::All, KindFilter::Photos, KindFilter::Videos, KindFilter::Books];
        let orientations = [Orientation::All, Orientation::Tall, Orientation::Wide, Orientation::Square];
        let at = |k: usize| r.get::<_, u32>(k).map(|n| n as usize);
        let (kind, orientation) = (kinds.get(at(2)?), orientations.get(at(3)?));
        let Some((&kind, &orientation)) = kind.zip(orientation) else { return Ok(None) };
        Ok(Some(crate::saved::Search { name: r.get(0)?, text: r.get(1)?, kind, orientation, used: r.get(4)? }))
    })?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?.into_iter().flatten().collect())
}

/// Makes `change` to the searches. Another rosier can have kept another search under the
/// name meanwhile. Both stay, as nobody was asked, and the later one has a number after its
/// name.
pub fn change_searches(conn: &Connection, change: &crate::saved::Change) -> Result<()> {
    use crate::saved::{Change, Search};
    let of = |s: &Search| (s.text.clone(), s.kind as i64, s.orientation as i64);
    // The one row `s` is, by its name or the one with a number.
    let row = |s: &Search| -> Result<Option<i64>> {
        let (text, kind, orientation) = of(s);
        let mut st = conn.prepare(
            "SELECT rowid, name FROM search WHERE text = ?1 AND kind = ?2 AND orientation = ?3 ORDER BY name <> ?4, rowid",
        )?;
        let rows =
            st.query_map(params![text, kind, orientation, s.name], |r| Ok((r.get(0)?, r.get::<_, String>(1)?)))?;
        for row in rows {
            let (id, name) = row?;
            let number = name.strip_prefix(s.name.as_str());
            let numbered = |n: &str| n.strip_prefix(' ').is_some_and(|n| n.parse::<u32>().is_ok());
            if number.is_some_and(|n| n.is_empty() || numbered(n)) {
                return Ok(Some(id));
            }
        }
        Ok(None)
    };
    // `name`, with a number if another has it.
    let free = |name: &str, but: Option<i64>| -> Result<String> {
        let mut st = conn.prepare("SELECT 1 FROM search WHERE name = ?1 AND rowid IS NOT ?2")?;
        let mut new = name.to_string();
        for n in 2.. {
            if !st.exists(params![new, but])? {
                break;
            }
            new = format!("{name} {n}");
        }
        Ok(new)
    };
    match change {
        Change::New(s) => {
            if row(s)?.is_none() {
                let (text, kind, orientation) = of(s);
                conn.execute(
                    "INSERT INTO search (name, text, kind, orientation, used) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![free(&s.name, None)?, text, kind, orientation, s.used],
                )?;
            }
        }
        Change::Rename { search, to } => {
            if let Some(id) = row(search)? {
                conn.execute("UPDATE search SET name = ?2 WHERE rowid = ?1", params![id, free(to, Some(id))?])?;
            }
        }
        Change::Used(s, at) => {
            if let Some(id) = row(s)? {
                conn.execute("UPDATE search SET used = ?2 WHERE rowid = ?1", params![id, at])?;
            }
        }
        Change::Delete(s) => {
            if let Some(id) = row(s)? {
                conn.execute("DELETE FROM search WHERE rowid = ?1", [id])?;
            }
        }
    }
    Ok(())
}

/// Deletes the tag `name`, made in private mode, if no file has it once the mode's own files are
/// gone. One on a file of the library is as any other from now on. One only on files of the
/// private folders of another rosier stays private, and goes with them.
pub fn forget_private_tag(conn: &Connection, name: &str) -> Result<()> {
    let unused = "DELETE FROM tag WHERE name = ?1 AND private AND NOT EXISTS (SELECT 1 FROM item_tag WHERE tag = name)";
    conn.execute(unused, [name])?;
    let kept = "UPDATE tag SET private = 0 WHERE name = ?1 AND EXISTS (
                    SELECT 1 FROM item_tag JOIN item ON item.id = item_tag.item_id JOIN source ON source.id = item.source_id
                    WHERE item_tag.tag = ?1 AND source.private = 0)";
    conn.execute(kept, [name])?;
    Ok(())
}

/// As `forget_private_tag` for all of them, while no other rosier runs.
pub(super) fn forget_private_tags(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "DELETE FROM tag WHERE private AND NOT EXISTS (SELECT 1 FROM item_tag WHERE tag = name);
         UPDATE tag SET private = 0 WHERE private;",
    )?;
    Ok(())
}

/// Item ids of the files hidden one by one.
pub fn hidden_items(conn: &Connection) -> Result<HashSet<i64>> {
    let mut st = conn.prepare("SELECT item_id FROM hidden_item")?;
    let rows = st.query_map([], |r| r.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn set_hidden_item(conn: &Connection, item_id: i64, hidden: bool) -> Result<()> {
    if hidden {
        conn.execute("INSERT OR IGNORE INTO hidden_item (item_id) VALUES (?1)", [item_id])?;
    } else {
        conn.execute("DELETE FROM hidden_item WHERE item_id = ?1", [item_id])?;
    }
    Ok(())
}

impl Marked {
    /// The files `ids`, for the tests.
    #[cfg(test)]
    pub fn of(ids: &[i64]) -> Self {
        Self { ids: ids.iter().copied().collect(), paths: HashSet::new() }
    }

    pub fn has(&self, e: &Entry) -> bool {
        self.ids.contains(&e.id) || self.paths.contains(&e.path)
    }
}
