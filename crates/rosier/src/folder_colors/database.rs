//! Folder colors on systems other than macOS, kept as rows of rosier's database
//! by folder path. The colors of a library folder's folders go with it, when
//! `db::remove_source` forgets it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::{Change, Color};
use anyhow::Result;
use rosier_store::Store;

pub fn read(conn: &Store, folders: &[PathBuf]) -> Result<HashMap<PathBuf, Vec<Color>>> {
    rosier_store::folder_colors(conn, folders, Color::numbered)
}

pub fn change(conn: &Store, dir: &Path, change: Change) -> Result<()> {
    let color = match change {
        Change::Put(color) => Some((color as u8, true)),
        Change::Take(color) => Some((color as u8, false)),
        Change::Toggle(color) => {
            let has = read(conn, &[dir.to_path_buf()])?.get(dir).is_some_and(|colors| colors.contains(&color));
            return self::change(conn, dir, if has { Change::Take(color) } else { Change::Put(color) });
        }
        Change::TakeAll => None,
    };
    rosier_store::set_folder_color(conn, dir, color)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    /// A database in a folder of its own, removed when dropped.
    fn scratch(name: &str) -> (rosier_media::test_dir::TempDir, Store) {
        let dir = rosier_media::test_dir::TempDir::new(name);
        let conn = db::initialize(&dir.join("t.db")).unwrap();
        (dir, conn)
    }

    #[test]
    fn a_folder_keeps_its_colors_in_the_order_they_were_put_on() {
        let (_dir, conn) = scratch("order");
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
    }

    #[test]
    fn a_toggle_goes_by_the_colors_saved() {
        let (_dir, conn) = scratch("toggle");
        db::add_source(&conn, Path::new("/m")).unwrap();
        let a = PathBuf::from("/m/Series A");
        let colors = |conn: &Store| read(conn, std::slice::from_ref(&a)).unwrap()[&a].clone();
        change(&conn, &a, Change::Toggle(Color::Red)).unwrap();
        assert_eq!(colors(&conn), [Color::Red]);
        // Picked twice before the first is read back, it is off again.
        change(&conn, &a, Change::Toggle(Color::Red)).unwrap();
        assert!(colors(&conn).is_empty());
        drop(conn);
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
        db::remove_source(&conn, db::sources(&conn).unwrap()[0].id).unwrap();
        assert!(read(&conn, std::slice::from_ref(&sibling)).unwrap()[&sibling].is_empty());
        // A save that comes after the removal keeps nothing.
        change(&conn, &inside, Change::Put(Color::Blue)).unwrap();
        change(&conn, &inside, Change::Toggle(Color::Green)).unwrap();
        assert!(read(&conn, std::slice::from_ref(&inside)).unwrap()[&inside].is_empty());
        drop(conn);
    }
}
