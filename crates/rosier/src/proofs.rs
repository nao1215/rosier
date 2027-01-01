//! Compares what rosier works out with the cases that Lean writes out beside its proofs in
//! `tests/proofs` (see `scripts/proofs.py`).

use rosier_media::book::Layout;
use rosier_media::media::Version;

use crate::db::{self, Watch};
use crate::library::{BookShift, Mark, Marked};

/// The lines of a table by their columns.
fn cases(table: &str) -> impl Iterator<Item = Vec<&str>> {
    table.lines().map(|line| line.split(' ').collect())
}

fn number<T: std::str::FromStr<Err: std::fmt::Debug>>(text: &str) -> T {
    text.parse().unwrap()
}

fn list(text: &str) -> Vec<usize> {
    if text == "-" { Vec::new() } else { text.split(',').map(number).collect() }
}

/// Views and rows start where the proofs in Pages.lean have them, and steps go from one to the next.
#[test]
fn pages_pair_as_proved() {
    for case in cases(include_str!("../../../tests/proofs/Pages.txt")) {
        let (n, cover, bits) = (number::<usize>(case[0]), case[1] == "1", number::<u32>(case[2]));
        let (starts, holding) = (list(case[3]), list(case[4]));
        let alone = |k: usize| bits >> k & 1 == 1;
        for rtl in [false, true] {
            let views = Layout { spread: true, rtl, vertical: false, cover };
            let rows = Layout { vertical: true, ..views }.rows_in(n, &alone);
            assert_eq!((0..rows.count()).map(|r| rows.start(r)).collect::<Vec<_>>(), starts, "{case:?}");
            for (p, &start) in holding.iter().enumerate() {
                assert_eq!((rows.start(rows.holding(p)), views.view_start_in(p, &alone)), (start, start), "{case:?}");
            }
            for (k, &start) in starts.iter().enumerate() {
                let end = starts.get(k + 1).copied();
                assert_eq!(views.view_in(start, n, &alone).len(), end.unwrap_or(n) - start, "{case:?}");
                assert_eq!(views.step_in(start, 1, n, &alone), end, "{case:?}");
                assert_eq!(views.step_in(start, -1, n, &alone), k.checked_sub(1).map(|k| starts[k]), "{case:?}");
            }
        }
    }
}

/// A page set, a setting and a place in a video go together with what is saved as Merge.lean has it.
#[test]
fn changes_go_together_as_proved() {
    let page = |set: &str| BookShift { skipped: (set == "1").then_some(3).into_iter().collect(), ..Default::default() };
    let setting = |value: &str| match value {
        "0" => "scope all\n".to_string(),
        value => format!("background {value}\nscope all\n"),
    };
    let watch = |text: &str| {
        let [duration, at, finished] = text.split('/').collect::<Vec<_>>()[..] else { return None };
        let duration = Some(number(duration)).filter(|d| *d > 0.0);
        Some(Watch { duration, position: number(at), at: number(at), finished: finished == "1" })
    };
    let dir = rosier_media::test_dir::TempDir::new("proofs");
    let conn = db::initialize(&dir.0.join("r.db")).unwrap();
    let sql = db::tests::sql(&conn);
    sql.execute("INSERT INTO source (id, path, added) VALUES (1, x'2f', 0)", []).unwrap();
    for (id, case) in cases(include_str!("../../../tests/proofs/Merge.txt")).enumerate() {
        let id = id as i64;
        sql.execute(
            "INSERT INTO item (id, source_id, path, kind, size, mtime) VALUES (?1, 1, ?2, 1, 1, 1)",
            (id, id.to_le_bytes()),
        )
        .unwrap();
        let saved = || db::watch(&conn).unwrap().remove(&id);
        match case[..] {
            ["page", kept, was, now, after] => {
                assert_eq!(page(kept).changed(&page(was), &page(now)), page(after), "{case:?}");
            }
            ["setting", kept, was, now, after] => {
                let text = crate::session::with_changes_of_others(&setting(now), &setting(was), &setting(kept));
                assert_eq!(text, setting(after), "{case:?}");
            }
            ["unfinished", kept, after] => {
                watch(kept).inspect(|kept| db::set_position(&conn, id, kept).unwrap());
                db::set_unfinished(&conn, id).unwrap();
                assert_eq!(saved(), watch(after), "{case:?}");
            }
            ["watch", kept, now, after] => {
                watch(kept).inspect(|kept| db::set_position(&conn, id, kept).unwrap());
                db::set_position(&conn, id, &watch(now).unwrap()).unwrap();
                assert_eq!(saved(), watch(after), "{case:?}");
            }
            _ => panic!("{case:?}"),
        }
    }
}

/// A mark fits the file it was given to as Files.lean has it.
#[test]
fn a_mark_fits_its_file_as_proved() {
    for case in cases(include_str!("../../../tests/proofs/Files.txt")) {
        let version =
            |k: usize| Version { size: number(case[k]), mtime: number(case[k + 1]), mtime_ns: number(case[k + 2]) };
        let mark = if case[6] == "1" { Mark::Loop(1, None) } else { Mark::Rating(1, 5) };
        let mark = Marked::of_no_library(mark, Some(version(3)));
        assert_eq!(mark.fits(Some(version(0))), case[7] == "1", "{case:?}");
        assert!(!mark.fits(None));
    }
}
