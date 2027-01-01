//! Has two rosiers on one library take the steps of the traces of `scans` in
//! `tests/models/library.qnt`, and compares the database with the model after each one. Each rosier
//! is a connection to the database and a writer of its own, as in rosier, without a window.

use std::sync::Arc;

use serde_json::Value;

use crate::db::{self, Look, Source, Watch};
use crate::library::{Mark, Marked};
use crate::saver::{Order, Writer};
use rosier_media::test_dir::TempDir;

struct Two {
    _dir: TempDir,
    film: std::path::PathBuf,
    src: Source,
    conns: [crate::db::Store; 2],
    writers: [Writer; 2],
    looks: [Option<Look>; 2],
    given: u64,
}

fn number(v: &Value) -> u64 {
    v.as_u64().unwrap()
}

impl Two {
    /// The film is there in its first version, and both rosiers know it.
    fn begin() -> Self {
        let dir = TempDir::new("model-scans");
        let folder = dir.0.join("media");
        std::fs::create_dir_all(&folder).unwrap();
        let film = folder.canonicalize().unwrap().join("a.mp4");
        std::fs::write(&film, b"x").unwrap();
        let path = dir.0.join("rosier.db");
        let mut conn = db::initialize(&path).unwrap();
        db::add_source(&conn, &folder).unwrap();
        let src = db::sources(&conn).unwrap().remove(0);
        db::sync_source(&mut conn, &src).unwrap();
        let conns = [conn, db::open(&path).unwrap()];
        let writers = [Writer::new(path.clone()), Writer::new(path)];
        Self { _dir: dir, film, src, conns, writers, looks: [None, None], given: 0 }
    }

    /// The number of the film as rosier `r` has it in its library.
    fn id(&self, r: usize) -> i64 {
        let items = db::present_items(&self.conns[r]).unwrap();
        items.iter().find(|e| e.path == self.film).expect("the film is in the library").id
    }

    /// Gives `mark` of the film to the writer of `r`, which saves it later.
    fn give(&mut self, r: usize, mark: Mark) {
        let id = self.id(r);
        let version = db::version_of(&self.conns[r], id).unwrap();
        self.given += 1;
        let marked = Marked::of_no_library(mark, version);
        self.writers[r].give(Order::Mark(self.given, Arc::new(marked)));
    }

    fn save(&mut self, r: usize) {
        let wrong = self.writers[r].save();
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    fn step(&mut self, state: &Value) {
        let (op, arg) = (state["op"].as_str().unwrap(), number(&state["arg"]) as usize);
        match op {
            "write" => std::fs::write(&self.film, vec![b'x'; arg]).unwrap(),
            "delete" => std::fs::remove_file(&self.film).unwrap(),
            "look" => self.looks[arg] = Some(db::look(&self.conns[arg], &self.src).unwrap()),
            "commit" | "overtaken" => {
                let look = self.looks[arg].take().unwrap();
                let written = db::write_look(&mut self.conns[arg], &self.src, look).unwrap();
                assert_eq!(written.is_some(), op == "commit", "{op}");
                if op == "overtaken" {
                    self.looks[arg] = Some(db::look(&self.conns[arg], &self.src).unwrap());
                }
            }
            "note" => {
                let (r, pos) = (arg / 10, (arg % 10) as f64 * 30.0);
                let at = number(&state["pending"][r]["at"]) as i64;
                let id = self.id(r);
                self.give(r, Mark::Watch(id, Watch { duration: None, position: pos, at, finished: false }));
            }
            "flush" => self.save(arg),
            "star" => {
                let r = arg / 10;
                let id = self.id(r);
                self.give(r, Mark::Rating(id, (arg % 10) as u8));
                self.save(r);
            }
            _ => panic!("no such step: {op}"),
        }
    }

    /// Compares the database with the model.
    fn compare(&self, state: &Value, at: &str) {
        let (db, conn) = (&state["db"], &self.conns[0]);
        let id = number(&db["id"]) as i64;
        let present = db::present_items(conn).unwrap().into_iter().find(|e| e.path == self.film).map(|e| e.id);
        let missing = db["missing"].as_bool().unwrap();
        assert_eq!(present, (!missing).then_some(id), "{at}: the film's number");
        let size = db::version_of(conn, id).unwrap().map(|v| v.size);
        assert_eq!(size, Some(number(&db["version"])), "{at}: the version");
        let stars = db::ratings(conn).unwrap().get(&id).copied().map_or(0, u64::from);
        assert_eq!(stars, number(&db["stars"]), "{at}: stars");
        let place = db::watch(conn).unwrap().get(&id).map_or((0, 0), |w| ((w.position / 30.0) as u64, w.at as u64));
        assert_eq!(place, (number(&db["place"]["pos"]), number(&db["place"]["at"])), "{at}: the place");
    }
}

#[test]
fn two_rosiers_scan_and_save_as_their_model() {
    let traces: Vec<Vec<Value>> = serde_json::from_str(include_str!("../../../../../tests/models/scans.json")).unwrap();
    for (k, trace) in traces.iter().enumerate() {
        let mut two = Two::begin();
        let mut at = format!("trace {k}");
        two.compare(&trace[0], &at);
        for state in &trace[1..] {
            at += &format!(", {} {}", state["op"].as_str().unwrap(), state["arg"]);
            two.step(state);
            two.compare(state, &at);
        }
    }
}
