//! Removes folders from the library, along with everything kept about their files.

use std::path::{Path, PathBuf};

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension as _, params};

use super::marks::forget_private_tags;
use super::{
    Source, all_or_nothing, blob_path, empty_log, entry_row, has_column, is_private, now, path_blob, source_of, sources,
};
use rosier_media::media::Entry;

/// Forgets a source, its files (and their playlist entries) and the colors of
/// its folders. The folder on disk is untouched.
///
/// Returns the files that went with it, missing ones too. SQLite gives their ids
/// to the next files that come in.
pub fn remove_source(conn: &Connection, id: i64) -> Result<Vec<Entry>> {
    let path = conn.query_row("SELECT path FROM source WHERE id = ?1", [id], |r| r.get(0)).optional()?;
    let Some(path) = path else { return Ok(Vec::new()) };
    let files = conn
        .prepare("SELECT id, path, kind, size, mtime, mtime_ns FROM item WHERE source_id = ?1")?
        .query_map([id], entry_row)?
        .collect::<rusqlite::Result<_>>()?;
    let path = blob_path(path);
    all_or_nothing(conn, || {
        // Added in private mode, it leaves nothing: once it is out, no start
        // knows any more that there is something to forget.
        let private = is_private(conn, id);
        forget_source(conn, &path)?;
        if private { forget_private_marks(conn, &path) } else { Ok(()) }
    })?;
    Ok(files)
}

/// Marks the source at `path` as added in private mode (`on`), or as the
/// library's for good.
#[cfg(test)]
pub(super) fn set_private(conn: &Connection, path: &Path, on: bool) -> Result<()> {
    let path = rosier_media::media::canonical_or_original(path);
    conn.execute("UPDATE source SET private = ?2 WHERE path = ?1", params![path_blob(&path), i64::from(on)])?;
    Ok(())
}

/// Forgets the sources added in private mode that a crash or a kill left. The
/// first viewer on the database runs it as it starts.
pub fn forget_private_sources(conn: &Connection) -> Result<()> {
    let paths: Vec<Vec<u8>> = {
        let mut st = conn.prepare("SELECT path FROM source WHERE private != 0")?;
        st.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?
    };
    let any = !paths.is_empty();
    for p in paths {
        forget_private_source(conn, &blob_path(p))?;
    }
    forget_private_tags(conn)?;
    if any { empty_log(conn) } else { Ok(()) }
}

/// Forgets the private source stored as `path`, and what is kept by path for it
/// and under it (turns, a book's bookmarks, view and pages set alone).
///
/// A folder removed by hand keeps those for when it is added again, but one
/// looked at in private mode leaves nothing. A folder that is the library's by
/// now (added in another rosier, or a folder around it or in it was) stays as
/// it is. Folders in it that were added for good become sources of their own. One
/// taken out by hand left nothing then, and what is there now is another's.
pub fn forget_private_source(conn: &Connection, path: &Path) -> Result<()> {
    // Together with the source: the next start finds what is left to forget
    // by the source's row alone.
    all_or_nothing(conn, || {
        let touches = |s: &Source| path.starts_with(&s.path) || s.path.starts_with(path);
        let all = sources(conn)?;
        if !all.iter().any(|s| s.path == path) || all.iter().any(|s| touches(s) && !is_private(conn, s.id)) {
            return Ok(());
        }
        keep_folders_in(conn, path)?;
        forget_source(conn, path)?;
        forget_private_marks(conn, path)
    })
}

/// Makes the folders in the source at `path` that were added for good (see
/// `add_source_in`) sources of their own, with their files.
fn keep_folders_in(conn: &Connection, path: &Path) -> Result<()> {
    let Some(from) = sources(conn)?.into_iter().find(|s| s.path == path) else { return Ok(()) };
    let mut kept = paths_in(conn, "kept_folder", path)?;
    // The outer one first. It holds those in it.
    kept.sort();
    let mut done: Vec<PathBuf> = Vec::new();
    for folder in kept {
        if done.iter().any(|d| folder.starts_with(d)) {
            continue;
        }
        conn.execute("INSERT INTO source (path, added) VALUES (?1, ?2)", params![path_blob(&folder), now()])?;
        let to = conn.last_insert_rowid();
        for table in ["item", "drive"] {
            conn.execute(
                &format!(
                    "UPDATE {table} SET source_id = ?1
                     WHERE source_id = ?2 AND (path = ?3 OR substr(path, 1, length(?4)) = ?4)"
                ),
                params![to, from.id, path_blob(&folder), path_blob(&folder.join(""))],
            )?;
        }
        done.push(folder);
    }
    Ok(())
}

/// The tables of what the user set for a file and is kept by its path (see
/// `by_path::ByPath`). A renamed file takes it along, and a folder added in
/// private mode leaves none of it.
pub(super) const BY_PATH: [&str; 5] = ["turn", "bookmark", "book_layout", "book_shift", "book_crop"];

/// Those of `BY_PATH` that a new file under a deleted one's name starts
/// without. The way to read a book stays with the name. The pages set alone
/// carry the file's size and time, and count for that file only.
const OF_THE_FILE: [&str; 3] = ["turn", "bookmark", "book_crop"];

/// What is kept by a file's id and was read from it, or is a place in it.
const OF_THE_CONTENT: [&str; 6] = ["taken", "shape", "prompt", "watch", "heat", "ab_loop"];

/// Forgets what file `id` had that is not so any more once it is edited. It keeps its marks.
pub(super) fn forget_content(conn: &Connection, id: i64) -> Result<()> {
    for table in OF_THE_CONTENT {
        conn.prepare_cached(&format!("DELETE FROM {table} WHERE item_id = ?1"))?.execute([id])?;
    }
    Ok(())
}

/// Forgets file `id`, deleted, as another has its name `path` now.
pub(super) fn forget_replaced(conn: &Connection, id: i64, path: &Path) -> Result<()> {
    conn.prepare_cached("DELETE FROM item WHERE id = ?1")?.execute([id])?;
    for table in OF_THE_FILE {
        conn.prepare_cached(&format!("DELETE FROM {table} WHERE path = ?1"))?.execute([path_blob(path)])?;
    }
    Ok(())
}

/// Puts by what is kept by path of the folder at `path` and of all in it, which is added in
/// private mode now. It was in the library before, and has that again after the mode.
pub(super) fn put_public_marks_by(conn: &Connection, path: &Path) -> Result<()> {
    let inside = "(path = ? OR substr(path, 1, length(?)) = ?)";
    let mut dirs = vec![path.to_path_buf()];
    // What a folder in it had was put by when that was added in private mode.
    dirs.extend(sources(conn)?.into_iter().map(|s| s.path).filter(|p| p != path && p.starts_with(path)));
    let only = format!("{inside}{}", format!(" AND NOT {inside}").repeat(dirs.len() - 1));
    let within: Vec<PathBuf> = dirs.iter().map(|d| d.join("")).collect();
    let of = || {
        let each = dirs.iter().zip(&within).flat_map(|(d, w)| [path_blob(d), path_blob(w), path_blob(w)]);
        rusqlite::params_from_iter(each)
    };
    for table in BY_PATH {
        conn.execute_batch(&format!("CREATE TABLE IF NOT EXISTS public_{table} AS SELECT * FROM {table} WHERE 0"))?;
        conn.execute(&format!("DELETE FROM public_{table} WHERE {only}"), of())?;
        conn.execute(&format!("INSERT INTO public_{table} SELECT * FROM {table} WHERE {only}"), of())?;
    }
    Ok(())
}

/// Deletes what private mode kept by path of the folder at `path` and of all in it, and puts back
/// what was there before (see `put_public_marks_by`).
fn forget_private_marks(conn: &Connection, path: &Path) -> Result<()> {
    forget_kept_by_path(conn, path)?;
    let within = path.join("");
    // A folder in it that stays in the library keeps what it has now.
    let stay: Vec<Source> = sources(conn)?.into_iter().filter(|s| s.path.starts_with(path)).collect();
    for table in BY_PATH {
        // Added before anything was put by.
        if !has_column(conn, &format!("public_{table}"), "path")? {
            continue;
        }
        let inside = "path = ?1 OR substr(path, 1, length(?2)) = ?2";
        for s in &stay {
            let within = s.path.join("");
            let own = params![path_blob(&s.path), path_blob(&within)];
            conn.execute(&format!("DELETE FROM public_{table} WHERE {inside}"), own)?;
        }
        let of = params![path_blob(path), path_blob(&within)];
        conn.execute(&format!("INSERT OR IGNORE INTO {table} SELECT * FROM public_{table} WHERE {inside}"), of)?;
        conn.execute(&format!("DELETE FROM public_{table} WHERE {inside}"), of)?;
    }
    Ok(())
}

/// Deletes what is kept by path of the folder at `path` and of all in it.
fn forget_kept_by_path(conn: &Connection, path: &Path) -> Result<()> {
    for table in BY_PATH {
        delete_in(conn, table, path)?;
    }
    Ok(())
}

/// The paths `table` has of the folder at `path` and of all in it.
fn paths_in(conn: &Connection, table: &'static str, path: &Path) -> Result<Vec<PathBuf>> {
    let mut st = conn
        .prepare(&format!("SELECT DISTINCT path FROM {table} WHERE path = ?1 OR substr(path, 1, length(?2)) = ?2"))?;
    let rows = st.query_map(params![path_blob(path), path_blob(&path.join(""))], |r| Ok(blob_path(r.get(0)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Deletes what `table` keeps for the folder at `path` and for all in it,
/// whose paths go on after its own and a separator. A source in it, which
/// `keep_folders_in` made, keeps its own.
fn delete_in(conn: &Connection, table: &'static str, path: &Path) -> Result<()> {
    let inside: Vec<Source> =
        sources(conn)?.into_iter().filter(|s| s.path != path && s.path.starts_with(path)).collect();
    if !inside.is_empty() {
        for p in paths_in(conn, table, path)?.iter().filter(|p| source_of(&inside, p).is_none()) {
            conn.execute(&format!("DELETE FROM {table} WHERE path = ?1"), [path_blob(p)])?;
        }
        return Ok(());
    }
    conn.execute(
        &format!("DELETE FROM {table} WHERE path = ?1 OR substr(path, 1, length(?2)) = ?2"),
        params![path_blob(path), path_blob(&path.join(""))],
    )?;
    Ok(())
}

/// Forgets the source stored as `path`, if there is one.
fn forget_source(conn: &Connection, path: &Path) -> Result<()> {
    all_or_nothing(conn, || {
        if conn.execute("DELETE FROM source WHERE path = ?1", [path_blob(path)])? > 0 {
            delete_in(conn, "folder_color", path)?;
            delete_in(conn, "recent", path)?;
            // Its hidden folders too. The sidebar lists them, and adding the
            // folder again would find them still hidden.
            delete_in(conn, "excluded", path)?;
            conn.execute(
                "DELETE FROM kept_folder WHERE path = ?1 OR substr(path, 1, length(?2)) = ?2",
                params![path_blob(path), path_blob(&path.join(""))],
            )?;
        }
        Ok(())
    })
}

#[cfg(test)]
pub fn remove_source_at(conn: &Connection, path: &Path) -> Result<()> {
    forget_source(conn, &rosier_media::media::canonical_or_original(path))
}

/// Has the next file take the number of one that went, as with a rosier up to
/// 0.23 on the same library.
#[cfg(test)]
pub fn give_numbers_again(conn: &Connection) {
    conn.execute_batch("DELETE FROM last_gone").unwrap();
}
