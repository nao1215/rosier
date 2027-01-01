//! Has rosier take the steps of the traces in `tests/models`, and compares it with the model after
//! each one (see `scripts/models.py`).

use std::collections::BTreeMap;

use serde_json::Value;

use super::*;
use crate::saver::BUSY;

mod on_board;
mod scans;

/// A read or a scan that is held, by its number in the model. The scan has 0.
type Held = BTreeMap<u64, async_channel::Sender<()>>;

struct Replay {
    h: Harness,
    folders: [PathBuf; 2],
    db: PathBuf,
    held: Held,
    /// The gates put up for what may begin next.
    next: Option<(async_channel::Sender<()>, async_channel::Sender<()>)>,
    /// How many reads and scans waited at their gates.
    waited: (usize, usize),
    /// The reads that did not look into the database yet. Dropping the first sender lets one look,
    /// and the second holds it after that.
    asked: BTreeMap<u64, [async_channel::Sender<()>; 2]>,
}

/// The version of each file in a list or 0, its stars, and which place the user is at.
type Files = Vec<(u64, u64, u64)>;

fn numbers(v: &Value) -> Vec<u64> {
    v.as_array().unwrap().iter().map(|n| n.as_u64().unwrap()).collect()
}

/// The folders and files of a list of the model.
fn modeled(list: &Value) -> (Vec<u64>, Files) {
    let versions = list["files"].as_array().unwrap().iter().map(|f| f["version"].as_u64().unwrap());
    let marks = numbers(&list["stars"]).into_iter().zip(numbers(&list["places"]));
    (numbers(&list["sources"]), versions.zip(marks).map(|(v, (stars, place))| (v, stars, place % 10)).collect())
}

impl Replay {
    fn path(&self, file: u64) -> PathBuf {
        self.folders[usize::from(file == 2)].join(format!("{file}.jpg"))
    }

    /// Writes version `version` of `file`, which is told by its size, or deletes it with 0.
    fn write(&self, file: u64, version: u64) {
        let path = self.path(file);
        match version {
            0 => _ = std::fs::remove_file(path),
            _ => std::fs::write(path, vec![b'x'; version as usize]).unwrap(),
        }
    }

    fn begin(cx: &mut TestAppContext, state: &Value) -> Self {
        let dir = TempDir::new("model");
        let root = dir.0.canonicalize().unwrap();
        let folders = ["first", "second"].map(|name| root.join(name));
        folders.iter().for_each(|f| std::fs::create_dir_all(f).unwrap());
        let db = root.join("data/rosier.db");
        let h = Harness::begin_in(cx, dir, Vec::new());
        let mut this = Self { h, folders, db, held: Held::new(), next: None, waited: (0, 0), asked: BTreeMap::new() };
        this.db = this.h.read(|r| r.base.home.db().to_path_buf());
        for (file, version) in numbers(&state["disk"]).into_iter().enumerate() {
            this.write(file as u64, version);
        }
        this.h.update(|r, _| r.base.ingest.unwatch());
        let first = this.folders[0].clone();
        this.h.update(|r, cx| {
            r.base.nav.set(Screen::Browse);
            r.load_library(vec![first], cx);
        });
        assert!(this.h.wait_for(|r| (r.base.ingest.is_loaded() && !r.is_reading()).then_some(())).is_some());
        this
    }

    /// Waits for `f`. `wait_for` would wait for the reads too, which are held.
    fn until(&mut self, f: impl Fn(&Rosier) -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            self.h.cx.run_until_parked();
            if self.h.read(&f) {
                return true;
            }
            if Instant::now() > deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// `Harness::update` without that wait.
    fn act(&mut self, f: impl FnOnce(&mut Rosier, &mut gpui::Context<Rosier>)) {
        self.h.cx.update(|_, cx| self.h.view.update(cx, f));
        self.h.cx.run_until_parked();
    }

    fn file(&mut self, file: u64) -> EntryIx {
        let path = self.path(file);
        self.h.read(|r| r.base.lib.find(&path)).expect("the file is on screen")
    }

    /// Waits until the writer tried to save everything it was given.
    fn saved(&mut self) {
        let told = self.h.read(|r| r.base.record.saver().saved());
        assert!(self.until(|_| told.try_recv().is_ok()));
    }

    /// Takes the step to `state`.
    fn step(&mut self, state: &Value) {
        let (op, arg) = (state["op"].as_str().unwrap(), state["arg"].as_u64().unwrap());
        // What begins from now on is held once it has read.
        let ((read, read_gate), (scan, scan_gate)) = (async_channel::bounded(1), async_channel::bounded(1));
        self.next = Some((read, scan));
        probe::close_gate("library", read_gate);
        probe::close_gate("folders", scan_gate.clone());
        probe::close_gate("new folders", scan_gate);
        self.h.cx.run_until_parked();
        self.waited = waited();
        match op {
            "star" => {
                let i = self.file(arg / 10);
                self.act(|r, cx| r.browser.set_rating(On::test(), &mut r.base, i, (arg % 10) as u8, cx));
                self.saved();
            }
            "watch" => {
                let i = self.file(arg / 10);
                self.act(|r, _| {
                    let noted = r.base.lib.record(i, (arg % 10) as f64 * 30.0, 99.0, false, 1).unwrap();
                    r.base.record.note(noted);
                    r.browser.save_watch(&mut r.base);
                });
                self.saved();
            }
            "another stars" => {
                let (conn, path) = (crate::db::open(&self.db).unwrap(), self.path(arg));
                let id = crate::db::present_items(&conn).unwrap().iter().find(|e| e.path == path).unwrap().id;
                crate::db::set_rating(&conn, id, 2).unwrap();
            }
            "write" | "delete" => {
                self.write(arg, numbers(&state["disk"])[arg as usize]);
                self.act(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
            }
            "read" => self.act(|r, cx| r.load_library(Vec::new(), cx)),
            "read later" => {
                let (looks, gate) = async_channel::bounded(1);
                self.act(|r, cx| {
                    probe::close_gate("library looks", gate);
                    r.load_library(Vec::new(), cx);
                });
                let asked = *numbers(&state["asked"]).iter().max().unwrap();
                self.asked.insert(asked, [looks, self.next.take().unwrap().0]);
            }
            "read looks" => {
                let [looks, read] = self.asked.remove(&arg).unwrap();
                self.next.as_mut().unwrap().0 = read;
                drop(looks);
            }
            "add folder" => {
                let folder = self.folders[1].clone();
                self.act(|r, cx| r.folders_picked(vec![folder], r.base.record.private().origin(), cx));
            }
            "remove folder" => {
                let folder = self.folders[1].clone();
                self.act(|r, cx| {
                    let id = r.base.lib.sources().iter().find(|s| s.path == folder).unwrap().id;
                    r.browser.remove_source(&mut r.base.lib, &r.base.settings, &r.base.record, &r.base.home, id, cx);
                });
            }
            "busy" => {
                if BUSY.lock().unwrap().insert(self.db.clone()) {
                    return;
                }
                BUSY.lock().unwrap().remove(&self.db);
                self.act(|r, _| r.base.record.again());
                self.saved();
            }
            "read ends" => drop(self.held.remove(&arg).unwrap()),
            "read fails" => self.held.remove(&arg).unwrap().try_send(()).unwrap(),
            "scan ends" => drop(self.held.remove(&0).unwrap()),
            _ => panic!("no such step: {op}"),
        }
    }

    /// Waits for what the model says is under way, and compares the rest.
    fn compare(&mut self, state: &Value, at: &str) {
        let (reads, scanning) = (numbers(&state["reads"]), state["scanning"].as_bool().unwrap());
        let new: Vec<u64> = reads.iter().copied().filter(|at| !self.held.contains_key(at)).collect();
        let scans = scanning && !self.held.contains_key(&0);
        let (before, wanted) = (self.waited, (reads.len() + self.asked.len(), scanning));
        let now = self.until(|r| {
            let (read, scanned) = waited();
            (r.base.record.reads(), r.base.ingest.scanning()) == wanted
                && read == before.0 + new.len()
                && scanned == before.1 + usize::from(scans)
        });
        let is = self.h.read(|r| ((r.base.record.reads(), r.base.ingest.scanning()), waited()));
        assert!(now, "{at}: under way {is:?}, wanted {wanted:?} after {before:?}");
        if let Some((read, scan)) = self.next.take() {
            new.first().map(|at| self.held.insert(*at, read));
            scans.then(|| self.held.insert(0, scan));
        }
        assert_eq!(self.h.read(|r| r.base.ingest.rescans_again()), state["again"].as_bool().unwrap(), "{at}: again");
        let paths = [0, 1, 2].map(|file| self.path(file));
        let number = |path: &Path| self.folders.iter().position(|f| f == path).unwrap() as u64;
        let screen = self.h.read(|r| {
            let lib = &r.base.lib;
            let of = |path: &PathBuf| {
                let Some(i) = lib.find(path) else { return (0, 0, 0) };
                (lib.entries()[i].size, u64::from(lib.rating(i)), place(lib.resume_at(i)))
            };
            let mut sources: Vec<u64> = lib.sources().iter().map(|s| number(&s.path)).collect();
            sources.sort_unstable();
            (sources, paths.iter().map(of).collect::<Files>())
        });
        assert_eq!(screen, modeled(&state["screen"]), "{at}: on screen");
        let conn = crate::db::open(&self.db).unwrap();
        let (items, stars) = (crate::db::present_items(&conn).unwrap(), crate::db::ratings(&conn).unwrap());
        let places = crate::db::watch(&conn).unwrap();
        let of = |path: &PathBuf| {
            let Some(e) = items.iter().find(|e| e.path == *path) else { return (0, 0, 0) };
            (e.size, u64::from(stars.get(&e.id).copied().unwrap_or(0)), place(places.get(&e.id).map(|w| w.position)))
        };
        let mut sources: Vec<u64> = crate::db::sources(&conn).unwrap().iter().map(|s| number(&s.path)).collect();
        sources.sort_unstable();
        assert_eq!((sources, paths.iter().map(of).collect::<Files>()), modeled(&state["db"]), "{at}: in the database");
    }
}

/// Which of the places of the model `at` is.
fn place(at: Option<f64>) -> u64 {
    (at.unwrap_or(0.0) / 30.0) as u64
}

/// How many reads of the library and scans of its folders waited at a gate.
fn waited() -> (usize, usize) {
    (probe::at_gate("library").0, probe::at_gate("folders").0 + probe::at_gate("new folders").0)
}

/// Replays every fourth trace, from the `first`.
fn replay(cx: &mut TestAppContext, first: usize) {
    let traces: Vec<Vec<Value>> = serde_json::from_str(include_str!("../../../../tests/models/library.json")).unwrap();
    for (k, trace) in traces.iter().enumerate().skip(first).step_by(4) {
        let mut replay = Replay::begin(cx, &trace[0]);
        let mut at = format!("trace {k}: {}", trace[0]["disk"]);
        replay.compare(&trace[0], &at);
        for state in &trace[1..] {
            at += &format!(", {} {}", state["op"].as_str().unwrap(), state["arg"]);
            replay.step(state);
            replay.compare(state, &at);
        }
        BUSY.lock().unwrap().remove(&replay.db);
    }
}

#[gpui::test]
fn the_library_does_as_its_model_1(cx: &mut TestAppContext) {
    replay(cx, 0);
}

#[gpui::test]
fn the_library_does_as_its_model_2(cx: &mut TestAppContext) {
    replay(cx, 1);
}

#[gpui::test]
fn the_library_does_as_its_model_3(cx: &mut TestAppContext) {
    replay(cx, 2);
}

#[gpui::test]
fn the_library_does_as_its_model_4(cx: &mut TestAppContext) {
    replay(cx, 3);
}
