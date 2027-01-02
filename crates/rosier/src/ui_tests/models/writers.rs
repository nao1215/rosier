//! Replay desktop and service edits against independent WAL connections.
//! A pending reply holds only values, never a database snapshot.
use crate::db;
use rosier_core::{Conflict, MarkKind, MarkUpdate, MarkVersion, Stars, Watch};
use rosier_media::test_dir::TempDir;
use rosier_store as store;
use serde_json::Value;

fn snapshot(db: &db::Store) -> [MarkVersion; 2] {
    let tx = db.transaction().unwrap();
    [MarkKind::Stars, MarkKind::Position].map(|kind| store::mark_version(&tx, 1, kind).unwrap().unwrap())
}

#[test]
fn desktop_and_server_agree_after_each_step() {
    let traces: Vec<Vec<Value>> =
        serde_json::from_str(include_str!("../../../../../tests/models/writers.json")).unwrap();
    for trace in traces {
        let dir = TempDir::new("writers");
        let root = dir.0.join("media");
        let path = dir.0.join("library.db");
        let film = root.join("a.mp4");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(&film, [1]).unwrap();
        let mut desktop = db::initialize(&path).unwrap();
        db::add_source(&desktop, &root).unwrap();
        let source = db::sources(&desktop).unwrap().remove(0);
        db::sync_source(&mut desktop, &source).unwrap();
        let mut seen = [snapshot(&desktop); 2];
        let mut peers = [desktop, store::open(&path).unwrap()];
        let mut pending = [None; 2];
        let mut scans = [None, None];
        let mut replies = [None; 2];
        for step in trace {
            let r = step["arg"].as_u64().unwrap() as usize;
            let conn = &mut peers[r];
            match step["op"].as_str().unwrap() {
                "init" => (),
                "edit" => {
                    let edit = &step["edit"];
                    let k = edit["kind"].as_u64().unwrap() as usize;
                    let value = edit["value"].as_u64().unwrap();
                    let change = if k == 0 {
                        MarkUpdate::Stars(Stars::new(value as u8))
                    } else {
                        MarkUpdate::Position(Watch { position: value as f64, at: 1, ..Watch::default() })
                    };
                    assert_eq!(seen[r][k].revision, edit["rev"]);
                    assert_eq!(seen[r][k].size, edit["version"]);
                    pending[r] = Some((seen[r][k], change));
                }
                "save" => {
                    let (expected, edit) = pending[r].take().unwrap();
                    let saved = db::update_mark(conn, expected, edit);
                    if step["conflict"] == true {
                        let conflict = saved.unwrap_err().downcast::<Conflict>().unwrap();
                        assert_eq!(conflict.current, Some(snapshot(conn)[edit.kind() as usize]));
                    } else {
                        assert_eq!(saved.unwrap().revision, expected.revision + 1);
                    }
                }
                "scan" => {
                    let size = snapshot(conn)[0].size + 1;
                    std::fs::write(&film, vec![1; size as usize]).unwrap();
                    scans[r] = Some(db::look(conn, &source).unwrap());
                }
                "commit" => {
                    let _ = db::write_look(conn, &source, scans[r].take().unwrap()).unwrap();
                }
                "read" => replies[r] = Some(snapshot(conn)),
                "reply" => {
                    let reply = replies[r].take().unwrap();
                    if reply == snapshot(conn) {
                        seen[r] = reply;
                    }
                    assert_eq!(seen[r][0].size, step["seen"]["version"]);
                    for (k, v) in seen[r].iter().enumerate() {
                        assert_eq!(v.revision, step["seen"]["marks"][k]["rev"]);
                    }
                }
                "restart" => {
                    *conn = db::open(&path).unwrap();
                    pending[r] = None;
                    scans[r] = None;
                    replies[r] = None;
                    seen[r] = snapshot(conn);
                }
                op => panic!("unknown step {op}"),
            }
            let expected = &step["db"];
            let versions = snapshot(conn);
            assert_eq!(versions[0].size, expected["version"]);
            for (k, v) in versions.iter().enumerate() {
                assert_eq!(v.revision, expected["marks"][k]["rev"]);
            }
            assert_eq!(db::ratings(conn).unwrap().get(&1).copied().unwrap_or(0), expected["marks"][0]["value"]);
            assert_eq!(
                db::watch(conn).unwrap().get(&1).map_or(0, |w| w.position as u64),
                expected["marks"][1]["value"]
            );
        }
    }
}
