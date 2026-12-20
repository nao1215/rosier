//! Folder colors on Windows and Linux: rows of rosier's database, by
//! folder path. The colors of a library folder's folders go with it, when
//! `db::remove_source` forgets it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::Result;
use rusqlite::{Connection, params};

use super::{Change, Color};
use crate::db::path_blob;

/// The colors of each of `folders`.
pub fn read(conn: &Connection, folders: &[PathBuf]) -> Result<HashMap<PathBuf, Vec<Color>>> {
    let mut of_folder = conn.prepare("SELECT color FROM folder_color WHERE path = ?1 ORDER BY rowid")?;
    let mut found = HashMap::new();
    for folder in folders {
        let numbers = of_folder.query_map([path_blob(folder)], |row| row.get(0))?.collect::<Result<Vec<i64>, _>>()?;
        found.insert(folder.clone(), numbers.into_iter().filter_map(Color::numbered).collect());
    }
    Ok(found)
}

/// Makes `change` to the colors of the folder `dir`.
pub fn change(conn: &Connection, dir: &Path, change: Change) -> Result<()> {
    let path = path_blob(dir);
    match change {
        // Not for a folder whose library folder is gone. A save that waited
        // behind the removal would keep its colors for a later add.
        Change::Put(_) if !crate::db::sources(conn)?.iter().any(|s| dir.starts_with(&s.path)) => 0,
        Change::Put(color) => conn
            .execute("INSERT OR IGNORE INTO folder_color (path, color) VALUES (?1, ?2)", params![path, color as u8])?,
        Change::Take(color) => {
            conn.execute("DELETE FROM folder_color WHERE path = ?1 AND color = ?2", params![path, color as u8])?
        }
        Change::Toggle(color) => {
            let has = read(conn, &[dir.to_path_buf()])?.get(dir).is_some_and(|colors| colors.contains(&color));
            return self::change(conn, dir, if has { Change::Take(color) } else { Change::Put(color) });
        }
        Change::TakeAll => conn.execute("DELETE FROM folder_color WHERE path = ?1", [path])?,
    };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    /// A database in a folder of its own, removed by the caller.
    fn scratch(name: &str) -> (PathBuf, Connection) {
        let dir = std::env::temp_dir().join(format!("rosier-folder-colors-db-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let conn = db::open(&dir.join("t.db")).unwrap();
        (dir, conn)
    }

    #[test]
    fn a_folder_keeps_its_colors_in_the_order_they_were_put_on() {
        let (dir, conn) = scratch("order");
        db::add_source(&conn, Path::new("/m")).unwrap();
        let (a, b) = (PathBuf::from("/m/Series A"), PathBuf::from("/m/Series B"));
        for color in [Color::Blue, Color::Red, Color::Blue, Color::Gray] {
            change(&conn, &a, Change::Put(color)).unwrap();
        }
        change(&conn, &b, Change::Put(Color::Green)).unwrap();
        let c = PathBuf::from("/m/Series C");
        let all = [a.clone(), b.clone(), c.clone()];
        let colors = read(&conn, &all).unwrap();
        assert_eq!(
            colors,
            HashMap::from([
                (a.clone(), vec![Color::Blue, Color::Red, Color::Gray]),
                (b.clone(), vec![Color::Green]),
                (c.clone(), vec![]),
            ])
        );
        assert_eq!(read(&conn, std::slice::from_ref(&b)).unwrap(), HashMap::from([(b.clone(), vec![Color::Green])]));

        change(&conn, &a, Change::Take(Color::Red)).unwrap();
        change(&conn, &a, Change::Take(Color::Orange)).unwrap();
        assert_eq!(read(&conn, &all).unwrap()[&a], [Color::Blue, Color::Gray]);
        change(&conn, &a, Change::TakeAll).unwrap();
        let left = read(&conn, &all).unwrap();
        assert_eq!(left, HashMap::from([(a, vec![]), (b, vec![Color::Green]), (c, vec![])]), "only that folder's");
        drop(conn);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_toggle_goes_by_the_colors_saved() {
        let (dir, conn) = scratch("toggle");
        db::add_source(&conn, Path::new("/m")).unwrap();
        let a = PathBuf::from("/m/Series A");
        let colors = |conn: &Connection| read(conn, std::slice::from_ref(&a)).unwrap()[&a].clone();
        change(&conn, &a, Change::Toggle(Color::Red)).unwrap();
        assert_eq!(colors(&conn), [Color::Red]);
        // Picked twice before the first is read back, it is off again.
        change(&conn, &a, Change::Toggle(Color::Red)).unwrap();
        assert!(colors(&conn).is_empty());
        drop(conn);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn colors_go_with_their_library_folder() {
        let (dir, conn) = scratch("removed");
        let library = dir.join("manga");
        let (inside, sibling) = (library.join("Series A"), dir.join("manga 2"));
        for folder in [&inside, &sibling] {
            std::fs::create_dir_all(folder).unwrap();
        }
        // Sources are stored canonical (/private/var on macOS, \\?\ on Windows).
        let (library, inside, sibling) =
            (library.canonicalize().unwrap(), inside.canonicalize().unwrap(), sibling.canonicalize().unwrap());
        db::add_source(&conn, &library).unwrap();
        db::add_source(&conn, &sibling).unwrap();
        for folder in [&library, &inside, &sibling] {
            change(&conn, folder, Change::Put(Color::Red)).unwrap();
        }
        let id = db::sources(&conn).unwrap().iter().find(|s| s.path == library).unwrap().id;
        db::remove_source(&conn, id).unwrap();
        let left = read(&conn, &[library.clone(), inside.clone(), sibling.clone()]).unwrap();
        assert_eq!(
            left,
            HashMap::from([(library, vec![]), (inside.clone(), vec![]), (sibling.clone(), vec![Color::Red])]),
            "a name that only starts the same stays"
        );
        db::remove_source_at(&conn, &sibling).unwrap();
        assert!(read(&conn, std::slice::from_ref(&sibling)).unwrap()[&sibling].is_empty());
        // A save that comes after the removal keeps nothing.
        change(&conn, &inside, Change::Put(Color::Blue)).unwrap();
        change(&conn, &inside, Change::Toggle(Color::Green)).unwrap();
        assert!(read(&conn, std::slice::from_ref(&inside)).unwrap()[&inside].is_empty());
        drop(conn);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
