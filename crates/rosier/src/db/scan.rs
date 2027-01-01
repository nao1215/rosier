//! Desktop scan policy. Skip our thumbnail cache and the viewer's data.
use super::{Source, Store, SyncStats};
use anyhow::Result;

pub fn sync_source(conn: &mut Store, src: &Source) -> Result<SyncStats> {
    sync_source_with(conn, src, cfg!(any(windows, target_os = "macos")))
}

pub(crate) fn sync_source_with(conn: &mut Store, src: &Source, ignore_case: bool) -> Result<SyncStats> {
    rosier_store::sync_source(conn, src, ignore_case, crate::dirs::scan)
}

#[cfg(test)]
pub(crate) fn look(conn: &Store, src: &Source) -> Result<rosier_store::Look> {
    rosier_store::look(conn, src, crate::dirs::scan)
}

#[cfg(test)]
mod tests {
    use super::super::tests::tmpdb;
    use super::super::*;
    use rosier_media::media::{self, Entry, Kind};
    use std::collections::HashMap;
    use std::path::Path;
    /// A file moved to another folder of its drive while that was out is found there, with its
    /// marks.
    #[test]
    fn a_file_moved_while_its_drive_was_out_keeps_its_marks() {
        let (d, mut c) = tmpdb();
        let photos = d.0.join("photos");
        std::fs::create_dir_all(photos.join("a")).unwrap();
        std::fs::write(photos.join("a/x.jpg"), b"x").unwrap();
        add_source(&c, &photos).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let id = present_items(&c).unwrap()[0].id;
        set_rating(&c, id, 4).unwrap();
        let drive = d.0.join("drive");
        std::fs::rename(&photos, &drive).unwrap();
        sync_source(&mut c, &src).unwrap();
        assert!(present_items(&c).unwrap().is_empty());
        std::fs::rename(drive.join("a"), drive.join("b")).unwrap();
        std::fs::rename(&drive, &photos).unwrap();
        sync_source(&mut c, &src).unwrap();
        let now = present_items(&c).unwrap();
        assert_eq!((now.len(), now[0].id, now[0].path.ends_with("b/x.jpg")), (1, id, true));
        assert_eq!(ratings(&c).unwrap()[&id], 4);
    }

    /// What a scan makes of files renamed and moved, some of them alike.
    #[test]
    fn moved_files_are_told_from_their_like() {
        let (d, mut c) = tmpdb();
        let root = d.0.join("media");
        std::fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000);
        // All of one size and time, as unpacked from an archive.
        let write = |name: &str, text: &str| {
            let path = root.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, text).unwrap();
            std::fs::File::options().write(true).open(&path).unwrap().set_modified(time).unwrap();
        };
        let mv = |from: &str, to: &str| {
            std::fs::create_dir_all(root.join(to).parent().unwrap()).unwrap();
            std::fs::rename(root.join(from), root.join(to)).unwrap();
        };
        add_source(&c, &root).unwrap();
        let src = sources(&c).unwrap().remove(0);
        for name in ["Old/cover.jpg", "Old/hidden/1.jpg", "Old/open/1.jpg", "A/2.jpg", "B/2.jpg", "Secret/3.jpg"] {
            write(name, "same");
        }
        write("Secret/4.jpg", "same");
        write("gone.jpg", "x");
        sync_source(&mut c, &src).unwrap();
        let ids = |c: &Store| -> HashMap<String, i64> {
            let name = |p: &Path| p.strip_prefix(&root).unwrap().to_str().unwrap().replace('\\', "/");
            present_items(c).unwrap().iter().map(|e| (name(&e.path), e.id)).collect()
        };
        let was = ids(&c);
        for dir in ["Old/hidden", "Secret"] {
            set_excluded(&c, &root.join(dir), true).unwrap();
        }
        // A folder that went whole takes along what is alike in it.
        mv("Old", "New");
        // One that went to two places takes its own settings to neither.
        mv("Secret/3.jpg", "X/3.jpg");
        mv("Secret/4.jpg", "Y/4.jpg");
        std::fs::remove_dir(root.join("Secret")).unwrap();
        // Gone from A, and like the one in B.
        std::fs::remove_file(root.join("A/2.jpg")).unwrap();
        std::fs::remove_file(root.join("gone.jpg")).unwrap();
        let stats = sync_source(&mut c, &src).unwrap();
        assert_eq!((stats.renamed.len(), stats.added, stats.missing), (5, 0, 2), "{stats:?}");
        let now = ids(&c);
        for (from, to) in [
            ("Old/cover.jpg", "New/cover.jpg"),
            ("Old/hidden/1.jpg", "New/hidden/1.jpg"),
            ("Old/open/1.jpg", "New/open/1.jpg"),
            ("Secret/3.jpg", "X/3.jpg"),
        ] {
            assert_eq!(was[from], now[to], "{from}");
        }
        let excluded = excluded_here(&c, &[]).unwrap();
        assert!(excluded.contains(&root.join("New/hidden")), "{excluded:?}");
        assert!(!excluded.iter().any(|d| d.ends_with("X") || d.ends_with("Y")), "{excluded:?}");
        // A copy of the one in B is not the one deleted before. One with nothing like it is back.
        write("C/2.jpg", "same");
        write("again/gone.jpg", "x");
        let stats = sync_source(&mut c, &src).unwrap();
        assert_eq!((stats.renamed.len(), stats.added), (1, 1), "{stats:?}");
        assert_eq!(ids(&c)["again/gone.jpg"], was["gone.jpg"]);
    }

    #[test]
    fn an_unreadable_folder_keeps_its_items_and_a_removed_disk_hides_them() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(folder.join("sub")).unwrap();
        std::fs::write(folder.join("photo.jpg"), b"x").unwrap();
        std::fs::write(folder.join("sub/inner.jpg"), b"x").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let id = present_items(&c).unwrap()[0].id;
        set_rating(&c, id, 5).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let sub = folder.join("sub");
            std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o000)).unwrap();
            // Root reads every folder; the check only means something without it.
            if std::fs::read_dir(&sub).is_err() {
                let s = sync_source(&mut c, &src).unwrap();
                assert_eq!((s.missing, s.unreadable), (0, 1));
                assert_eq!(present_items(&c).unwrap().len(), 2, "inner.jpg was not seen, not deleted");
            }
            std::fs::set_permissions(&sub, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        // A disk taken out: its items go missing, keeping their ratings.
        std::fs::rename(&folder, d.0.join("offline")).unwrap();
        assert_eq!(sync_source(&mut c, &src).unwrap().missing, 2);
        assert!(present_items(&c).unwrap().is_empty());
        std::fs::rename(d.0.join("offline"), &folder).unwrap();
        assert_eq!(sync_source(&mut c, &src).unwrap().changed, 2);
        assert_eq!(ratings(&c).unwrap()[&id], 5);
    }

    #[test]
    fn regression_a_new_file_under_a_deleted_files_name_starts_without_its_marks() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("ComfyUI_00001_.png"), b"first").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let id = present_items(&c).unwrap()[0].id;
        set_favorite(&c, id, true).unwrap();
        set_rating(&c, id, 5).unwrap();
        let path = present_items(&c).unwrap()[0].path.clone();
        set_turn(&c, &path, 1).unwrap();
        set_bookmark(&c, &path, 2, true).unwrap();
        set_crop(&c, &path, true).unwrap();
        // Deleted while its folder is there, then another picture is saved
        // under the same name (an image generator counting from 1 again).
        std::fs::remove_file(folder.join("ComfyUI_00001_.png")).unwrap();
        assert_eq!(sync_source(&mut c, &src).unwrap().missing, 1);
        std::fs::write(folder.join("ComfyUI_00001_.png"), b"another picture").unwrap();
        sync_source(&mut c, &src).unwrap();
        assert_eq!(present_items(&c).unwrap().len(), 1);
        assert!(favorites(&c).unwrap().is_empty(), "the new picture is not a favorite");
        assert!(ratings(&c).unwrap().is_empty(), "the new picture has no stars");
        assert!(turns(&c).unwrap().is_empty(), "nor the old one's turn");
        assert!(bookmarks(&c).unwrap().is_empty(), "nor its bookmarks");
        assert!(crops(&c).unwrap().is_empty(), "nor its margins");
    }

    /// The id of a file dropped for a new one under its name is given back,
    /// for what is known of it to be let go. The new file has one of its own.
    #[test]
    fn a_replaced_file_gives_back_its_id() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("ComfyUI_00001_.png"), b"first").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let id = present_items(&c).unwrap()[0].id;
        std::fs::remove_file(folder.join("ComfyUI_00001_.png")).unwrap();
        sync_source(&mut c, &src).unwrap();
        std::fs::write(folder.join("ComfyUI_00001_.png"), b"another picture").unwrap();
        let stats = sync_source(&mut c, &src).unwrap();
        assert_eq!(stats.replaced_ids, vec![id]);
        assert_ne!(present_items(&c).unwrap()[0].id, id);
    }

    #[test]
    fn a_case_rename_onto_a_name_with_old_marks_still_scans() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("Photo.jpg"), b"x").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let old = present_items(&c).unwrap()[0].path.clone();
        set_turn(&c, &old, 1).unwrap();
        // A turn left under the new name by a file there before (a folder
        // removed keeps turns by path).
        let new = old.with_file_name("PHOTO.jpg");
        set_turn(&c, &new, 3).unwrap();
        std::fs::rename(folder.join("Photo.jpg"), folder.join("PHOTO.jpg")).unwrap();
        sync_source_with(&mut c, &src, true).expect("the scan goes through");
        assert_eq!(turns(&c).unwrap().get(&new), Some(&1), "the file keeps its own turn");
    }

    #[test]
    fn two_files_that_differ_in_case_keep_their_own_marks() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("photo.jpg"), b"x").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let id = present_items(&c).unwrap()[0].id;
        set_rating(&c, id, 4).unwrap();
        // A volume that tells case apart (case-sensitive APFS) holds another
        // file beside it, named in capitals. It sorts first. Where the
        // volume ignores case (Windows, macOS by default) there is no such
        // second file to make.
        if folder.join("PHOTO.jpg").exists() {
            return;
        }
        std::fs::write(folder.join("PHOTO.jpg"), b"another").unwrap();
        sync_source_with(&mut c, &src, true).unwrap();
        let items = present_items(&c).unwrap();
        assert_eq!(items.len(), 2);
        let lower = items.iter().find(|e| e.path.ends_with("photo.jpg")).unwrap();
        assert_eq!(lower.id, id, "the file keeps its own row");
        assert_eq!(ratings(&c).unwrap().len(), 1);
    }

    #[test]
    fn a_name_changed_in_case_only_keeps_the_file_on_a_folder_that_ignores_case() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("Photo.jpg"), b"x").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let id = present_items(&c).unwrap()[0].id;
        set_rating(&c, id, 4).unwrap();
        set_hidden_item(&c, id, true).unwrap();
        // Windows and macOS ignore case, so Explorer renames Photo.jpg to
        // PHOTO.jpg in place.
        std::fs::rename(folder.join("Photo.jpg"), folder.join("PHOTO.jpg")).unwrap();
        sync_source_with(&mut c, &src, true).unwrap();
        let items = present_items(&c).unwrap();
        assert_eq!(items.len(), 1);
        assert!(items[0].path.ends_with("PHOTO.jpg"));
        assert_eq!(items[0].id, id, "the same file, with its stars");
        assert_eq!(ratings(&c).unwrap()[&id], 4);
        assert!(hidden_items(&c).unwrap().contains(&id), "and still hidden");
    }

    #[test]
    fn a_file_edited_while_its_disk_was_out_keeps_its_marks() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("photo.jpg"), b"x").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let id = present_items(&c).unwrap()[0].id;
        set_favorite(&c, id, true).unwrap();
        set_rating(&c, id, 4).unwrap();
        // The disk is taken out, the photo edited on another computer, and
        // the disk put back.
        std::fs::rename(&folder, d.0.join("offline")).unwrap();
        assert_eq!(sync_source(&mut c, &src).unwrap().missing, 1);
        std::fs::write(d.0.join("offline/photo.jpg"), b"edited elsewhere").unwrap();
        std::fs::rename(d.0.join("offline"), &folder).unwrap();
        sync_source(&mut c, &src).unwrap();
        assert_eq!(present_items(&c).unwrap()[0].id, id);
        assert_eq!(favorites(&c).unwrap(), vec![id]);
        assert_eq!(ratings(&c).unwrap()[&id], 4);
    }

    #[test]
    fn an_edited_file_forgets_its_shape() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("photo.jpg"), b"x").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let e = present_items(&c).unwrap().remove(0);
        assert!(set_shape_if_unchanged(&c, &e, (40, 30)).unwrap());
        assert_eq!(shapes(&c).unwrap().get(&e.id), Some(&(40, 30)));
        // Read from another version of the file: not kept.
        assert!(!set_shape_if_unchanged(&c, &Entry { size: e.size + 1, ..e.clone() }, (1, 1)).unwrap());
        assert_eq!(shapes(&c).unwrap().get(&e.id), Some(&(40, 30)));
        // Rewritten (another size): read again.
        std::fs::write(folder.join("photo.jpg"), b"xy").unwrap();
        assert_eq!(sync_source(&mut c, &src).unwrap().changed_ids, vec![e.id]);
        assert_eq!(shapes(&c).unwrap().get(&e.id), None);
    }

    #[test]
    fn a_replaced_video_forgets_its_length_and_place() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("clip.webm"), b"x").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let id = present_items(&c).unwrap()[0].id;
        set_position(&c, id, &Watch { duration: Some(60.0), position: 30.0, at: 1, ..Default::default() }).unwrap();
        set_heat(&c, id, &[1.0, 2.0]).unwrap();
        set_loop(&c, id, Some((5.0, 9.5))).unwrap();
        // Unchanged, or back from a drive taken out: kept.
        sync_source(&mut c, &src).unwrap();
        std::fs::rename(&folder, d.0.join("offline")).unwrap();
        sync_source(&mut c, &src).unwrap();
        std::fs::rename(d.0.join("offline"), &folder).unwrap();
        sync_source(&mut c, &src).unwrap();
        assert_eq!(watch(&c).unwrap()[&id].position, 30.0);
        assert_eq!(heat(&c).unwrap()[&id], vec![1.0, 2.0]);
        assert_eq!(loops(&c).unwrap()[&id], (5.0, 9.5));
        // Another video under the same name: neither is its.
        std::fs::write(folder.join("clip.webm"), b"xy").unwrap();
        assert_eq!(sync_source(&mut c, &src).unwrap().changed_ids, vec![id]);
        assert!(watch(&c).unwrap().is_empty());
        assert!(heat(&c).unwrap().is_empty());
        assert!(loops(&c).unwrap().is_empty());
    }

    #[test]
    fn sync_tracks_added_changed_and_missing_files() {
        let (d, mut c) = tmpdb();
        let media = d.0.join("media");
        std::fs::create_dir_all(&media).unwrap();
        std::fs::write(media.join("a.jpg"), b"x").unwrap();
        std::fs::write(media.join("b.mp4"), b"y").unwrap();
        add_source(&c, &media).unwrap();
        let src = sources(&c).unwrap().remove(0);
        assert_eq!(sync_source(&mut c, &src).unwrap(), SyncStats { added: 2, ..SyncStats::default() });
        assert!(sync_source(&mut c, &src).unwrap().is_empty());
        // Moved out (to the trash, say) and back: the same row comes back
        // instead of a new one.
        std::fs::rename(media.join("a.jpg"), d.0.join("a.jpg")).unwrap();
        assert_eq!(sync_source(&mut c, &src).unwrap().missing, 1);
        assert_eq!(present_items(&c).unwrap().len(), 1);
        std::fs::rename(d.0.join("a.jpg"), media.join("a.jpg")).unwrap();
        let s = sync_source(&mut c, &src).unwrap();
        assert_eq!((s.added, s.changed), (0, 1));
    }

    /// Only what was deleted is reported gone, once, and as it was. Files of a
    /// folder taken out come back, so theirs is not.
    #[test]
    fn a_deleted_file_is_reported_gone_once_and_a_drive_taken_out_is_not() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("a.jpg"), b"four").unwrap();
        std::fs::write(folder.join("b.mp4"), b"y").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let was = present_items(&c).unwrap().into_iter().find(|e| e.path.ends_with("a.jpg")).unwrap();
        std::fs::rename(&folder, d.0.join("offline")).unwrap();
        assert_eq!(sync_source(&mut c, &src).unwrap().gone, []);
        // Deleted while the drive was out.
        std::fs::remove_file(d.0.join("offline/a.jpg")).unwrap();
        std::fs::rename(d.0.join("offline"), &folder).unwrap();
        assert_eq!(sync_source(&mut c, &src).unwrap().gone, [was]);
        assert_eq!(sync_source(&mut c, &src).unwrap().gone, []);
        std::fs::remove_file(folder.join("b.mp4")).unwrap();
        let gone = sync_source(&mut c, &src).unwrap().gone;
        assert_eq!((gone.len(), gone[0].kind), (1, Kind::Video));
    }

    #[test]
    fn a_file_added_ahead_is_in_the_index_before_the_scan_and_once_after() {
        let (d, mut c) = tmpdb();
        std::fs::create_dir_all(d.0.join("media/sub")).unwrap();
        // Sources are kept canonical (/private/var on macOS).
        let media = d.0.join("media").canonicalize().unwrap();
        std::fs::write(media.join("a.jpg"), b"x").unwrap();
        std::fs::write(media.join("sub/b.jpg"), b"y").unwrap();
        std::fs::write(media.join("notes.txt"), b"z").unwrap();
        add_source(&c, &media).unwrap();
        add_file(&c, &media.join("a.jpg")).unwrap();
        // Not shown by rosier, or outside every source: left out.
        add_file(&c, &media.join("notes.txt")).unwrap();
        add_file(&c, &d.0.join("elsewhere.jpg")).unwrap();
        let items = present_items(&c).unwrap();
        assert_eq!(items.iter().map(|e| e.path.clone()).collect::<Vec<_>>(), vec![media.join("a.jpg")]);
        let src = sources(&c).unwrap().remove(0);
        assert_eq!(sync_source(&mut c, &src).unwrap(), SyncStats { added: 1, ..SyncStats::default() });
        assert_eq!(present_items(&c).unwrap().len(), 2);
    }

    /// A hidden folder renamed in case only stays hidden.
    #[test]
    fn a_hidden_folder_renamed_in_case_only_stays_hidden() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(folder.join("Private/deep")).unwrap();
        std::fs::write(folder.join("Private/deep/1.jpg"), b"x").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        crate::db::set_excluded(&c, &src.path.join("Private"), true).unwrap();
        assert!(crate::db::visible_items(&c).unwrap().is_empty());
        std::fs::rename(folder.join("Private"), folder.join("PRIVATE")).unwrap();
        sync_source_with(&mut c, &src, true).unwrap();
        assert_eq!(present_items(&c).unwrap().len(), 1);
        assert!(crate::db::visible_items(&c).unwrap().is_empty(), "still hidden");
        assert_eq!(crate::db::excluded_here(&c, &[]).unwrap(), vec![src.path.join("PRIVATE")]);
    }

    /// A comic in volumes, whose size and time are those of all of them, read half way.
    fn a_set_read_half_way(d: &Path) -> (Store, Source, media::Entry) {
        let folder = d.join("media/manga");
        std::fs::create_dir_all(&folder).unwrap();
        let names: Vec<String> = (1..=3).map(|k| format!("story.part{k}.rar")).collect();
        for (name, volume) in names.iter().zip(rosier_media::rarset::tests::rar(rars::ArchiveVersion::Rar50, 4, true)) {
            std::fs::write(folder.join(name), volume).unwrap();
        }
        let mut c = initialize(&d.join("sets.db")).unwrap();
        add_source(&c, &d.join("media")).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let mut items = present_items(&c).unwrap();
        assert_eq!(items.len(), 1);
        let e = items.remove(0);
        set_rating(&c, e.id, 4).unwrap();
        let w = crate::db::Watch { duration: Some(4.0), position: 2.0, at: 1, finished: false };
        crate::db::set_position(&c, e.id, &w).unwrap();
        (c, src, e)
    }

    /// Moved out of the library and back, and opened before the next scan.
    #[test]
    fn a_comic_in_volumes_opened_when_it_is_back_keeps_its_marks() {
        let d = rosier_media::test_dir::TempDir::new("set-back");
        let (mut c, src, e) = a_set_read_half_way(&d.0);
        let manga = e.path.parent().unwrap();
        std::fs::create_dir_all(d.0.join("media/other")).unwrap();
        std::fs::rename(manga, d.0.join("elsewhere")).unwrap();
        assert_eq!(sync_source(&mut c, &src).unwrap().missing, 1);
        std::fs::rename(d.0.join("elsewhere"), manga).unwrap();
        assert!(!add_file(&c, &e.path).unwrap(), "the same book");
        assert_eq!(ratings(&c).unwrap().get(&e.id), Some(&4));
        assert!(crate::db::watch(&c).unwrap().contains_key(&e.id));
        assert_eq!(sync_source(&mut c, &src).unwrap().changed, 0, "as the scan has it");
    }

    #[test]
    fn a_comic_in_volumes_keeps_its_place_when_its_folder_changes_case() {
        let d = rosier_media::test_dir::TempDir::new("set-case");
        let (mut c, src, e) = a_set_read_half_way(&d.0);
        std::fs::rename(e.path.parent().unwrap(), d.0.join("media/Manga")).unwrap();
        let stats = sync_source_with(&mut c, &src, true).unwrap();
        assert_eq!((stats.renamed.len(), stats.changed_ids.len()), (1, 0));
        assert!(crate::db::watch(&c).unwrap().contains_key(&e.id));
        assert_eq!(sync_source_with(&mut c, &src, true).unwrap().changed, 0);
    }

    /// A file opened from outside whose drive is back, and which was replaced
    /// meanwhile, keeps its stars and not the place in the one before.
    #[test]
    fn a_file_opened_from_a_drive_that_is_back_has_no_old_place() {
        let (d, mut c) = tmpdb();
        let folder = d.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("a.mp4"), b"x").unwrap();
        add_source(&c, &folder).unwrap();
        let src = sources(&c).unwrap().remove(0);
        sync_source(&mut c, &src).unwrap();
        let e = present_items(&c).unwrap().remove(0);
        set_rating(&c, e.id, 4).unwrap();
        let w = crate::db::Watch { duration: Some(120.0), position: 30.0, at: 1, finished: false };
        crate::db::set_position(&c, e.id, &w).unwrap();
        std::fs::rename(&folder, d.0.join("offline")).unwrap();
        sync_source(&mut c, &src).unwrap();
        std::fs::write(d.0.join("offline/a.mp4"), b"another").unwrap();
        std::fs::rename(d.0.join("offline"), &folder).unwrap();
        add_file(&c, &e.path).unwrap();
        let now = crate::db::visible_item(&c, &e.path).unwrap().expect("it can open at once");
        assert_eq!((now.id, now.size), (e.id, 7));
        assert_eq!(ratings(&c).unwrap()[&e.id], 4);
        assert!(!crate::db::watch(&c).unwrap().contains_key(&e.id));
    }
}
