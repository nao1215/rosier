//! Has rosier take the steps of the traces of `tests/models/board.qnt`, and compares the board,
//! whether a step can be undone or redone, and the database with the model after each one.

use serde_json::Value;

use super::super::board::{Open, open};
use super::*;
use crate::board::Source;

struct Replay {
    b: Option<Open>,
    names: [PathBuf; 2],
    db: PathBuf,
    /// Holds the picture that is read for the board.
    coming: Option<async_channel::Sender<()>>,
    notes: usize,
}

impl Replay {
    fn begin(cx: &mut TestAppContext) -> Self {
        let mut b = open(cx);
        let dir = b.h.read(|r| r.base.lib.sources()[0].path.join("trip"));
        let names = [dir.join("img_0.jpg"), dir.join("renamed.jpg")];
        let db = b.h.read(|r| r.base.home.db().to_path_buf());
        let mut replay = Self { b: Some(b), names, db, coming: None, notes: 0 };
        replay.unwatch();
        replay
    }

    /// Only the steps of the trace scan. The watch began as the library was read, and a rename
    /// would be scanned once the folder was quiet for a while, on a slow machine amid the trace.
    fn unwatch(&mut self) {
        self.b().h.update(|r, _| r.base.ingest.unwatch());
        assert!(self.b().h.read(|r| !r.base.ingest.watches()), "the folders are watched still");
    }

    fn b(&mut self) -> &mut Open {
        self.b.as_mut().unwrap()
    }

    /// Changes the board as the user would.
    fn change(&mut self, f: impl FnOnce(&mut crate::board::Board) -> bool + 'static) {
        self.b().h.update(|r, cx| r.boards.change(&mut r.base.ingest, &r.base.record, |b| f(b.board_mut()), cx));
    }

    fn step(&mut self, cx: &mut TestAppContext, state: &Value, was: &Value) {
        let (op, arg) = (state["op"].as_str().unwrap(), state["arg"].as_u64().unwrap() as usize);
        match op {
            "put" => {
                let path = self.names[was["name"].as_u64().unwrap() as usize].clone();
                let (shut, gate) = async_channel::bounded::<()>(1);
                self.b().h.update(|r, cx| {
                    probe::close_gate("board", gate);
                    r.boards.put(
                        On::test(),
                        &r.base.lib,
                        &r.base.nav,
                        &mut r.base.ingest,
                        &r.base.record,
                        &r.base.home,
                        vec![Source { path, page: None }],
                        cx,
                    );
                });
                assert!(self.b().h.wait_for(|r| (r.boards.work.came_so_far() == 1).then_some(())).is_some());
                self.coming = Some(shut);
            }
            "comes" => {
                drop(self.coming.take());
                assert!(self.b().h.wait_for(|r| (!r.boards.busy()).then_some(())).is_some());
            }
            "rename" | "rename elsewhere" => {
                std::fs::rename(&self.names[1 - arg], &self.names[arg]).unwrap();
                if op == "rename" {
                    self.scan(arg);
                } else {
                    let mut conn = crate::db::open(&self.db).unwrap();
                    let src = crate::db::sources(&conn).unwrap().remove(0);
                    crate::db::sync_source(&mut conn, &src).unwrap();
                }
            }
            "scan" => self.scan(arg),
            "note" => {
                self.notes += 1;
                let x = 200.0 * self.notes as f32;
                self.change(move |b| b.add_note("note", (x, 600.0, 60.0, 20.0), 0).is_some());
            }
            "undo" => self.change(|b| b.undo()),
            "redo" => self.change(|b| b.redo()),
            "busy" => {
                if BUSY.lock().unwrap().insert(self.db.clone()) {
                    return;
                }
                BUSY.lock().unwrap().remove(&self.db);
                self.b().h.update(|r, _| r.base.record.again());
            }
            "restart" => {
                let b = self.b.take().unwrap();
                self.b = Some(b.restart(cx));
                self.unwatch();
            }
            _ => panic!("no such step: {op}"),
        }
    }

    /// Scans the library, which finds the picture by the name `name`.
    fn scan(&mut self, name: usize) {
        let to = self.names[name].clone();
        self.b().h.update(|r, cx| r.base.ingest.rescan(&r.base.lib, &mut r.base.record, &r.base.home, cx));
        assert!(self.b().h.wait_for(|r| r.base.lib.find(&to)).is_some(), "the library has {to:?}");
    }

    /// What lies on a board as the model has it, in order.
    fn kinds(&self, items: &[std::sync::Arc<crate::board::Item>]) -> Vec<u64> {
        let kind = |i: &crate::board::Item| match &i.source {
            None => 2,
            Some(s) => self.names.iter().position(|n| *n == s.path).map_or(99, |k| 10 + k as u64),
        };
        items.iter().map(|i| kind(i)).collect()
    }

    fn compare(&mut self, state: &Value, at: &str) {
        // In order, which is how they lie on one another and are saved.
        let list = |v: &Value| -> Vec<u64> { v.as_array().unwrap().iter().map(|n| n.as_u64().unwrap()).collect() };
        let busy = state["busy"].as_bool().unwrap();
        if !busy {
            assert!(self.b().h.wait_for(|r| (!r.boards.owes()).then_some(())).is_some(), "{at}: not saved");
        }
        self.b().settle();
        let items = self.b().items();
        assert_eq!(self.kinds(&items), list(&state["board"]), "{at}: on the board");
        let steps = self.b().h.read(|r| (r.boards.board().can_undo(), r.boards.board().can_redo()));
        let wanted = (!state["undo"].as_array().unwrap().is_empty(), !state["redo"].as_array().unwrap().is_empty());
        assert_eq!(steps, wanted, "{at}: what can be undone and redone");
        let id = self.b().h.read(|r| r.boards.desk.id());
        let conn = crate::db::open(&self.db).unwrap();
        let kept = id.and_then(|id| crate::db::boards::load(&conn, id).unwrap());
        let kept = kept.map_or_else(Vec::new, |b| self.kinds(b.items()));
        assert_eq!(kept, list(&state["db"]), "{at}: in the database");
    }
}

#[gpui::test]
fn the_board_does_as_its_model(cx: &mut TestAppContext) {
    let traces: Vec<Vec<Value>> = serde_json::from_str(include_str!("../../../../../tests/models/board.json")).unwrap();
    for (k, trace) in traces.iter().enumerate() {
        let mut replay = Replay::begin(cx);
        let mut at = format!("trace {k}");
        replay.compare(&trace[0], &at);
        for (was, state) in trace.iter().zip(&trace[1..]) {
            at += &format!(", {} {}", state["op"].as_str().unwrap(), state["arg"]);
            replay.step(cx, state, was);
            replay.compare(state, &at);
        }
        BUSY.lock().unwrap().remove(&replay.db);
    }
}
