//! Folder colors, ordered as the user applied them.
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::Result;
use rusqlite::params;

use super::{Store, path_blob, sources};

pub fn folder_colors<T>(
    conn: &Store,
    folders: &[PathBuf],
    color: fn(i64) -> Option<T>,
) -> Result<HashMap<PathBuf, Vec<T>>> {
    let mut of_folder = conn.sql.prepare("SELECT color FROM folder_color WHERE path = ?1 ORDER BY rowid")?;
    let mut found = HashMap::new();
    for folder in folders {
        let numbers = of_folder.query_map([path_blob(folder)], |row| row.get(0))?;
        let colors = numbers.filter_map(|n| n.map(color).transpose()).collect::<rusqlite::Result<_>>()?;
        found.insert(folder.clone(), colors);
    }
    Ok(found)
}

/// None removes all colors. Ignore a late addition if the source has gone.
pub fn set_folder_color(conn: &Store, dir: &Path, color: Option<(u8, bool)>) -> Result<()> {
    let path = path_blob(dir);
    match color {
        Some((_, true)) if !sources(conn)?.iter().any(|s| dir.starts_with(&s.path)) => 0,
        Some((color, true)) => conn
            .sql
            .execute("INSERT OR IGNORE INTO folder_color (path, color) VALUES (?1, ?2)", params![path, color])?,
        Some((color, false)) => {
            conn.sql.execute("DELETE FROM folder_color WHERE path = ?1 AND color = ?2", params![path, color])?
        }
        None => conn.sql.execute("DELETE FROM folder_color WHERE path = ?1", [path])?,
    };
    Ok(())
}
