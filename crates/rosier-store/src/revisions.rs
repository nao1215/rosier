//! Conditional saves. Removing a mark must not remove its revision.

use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result};
use rosier_core::{Conflict, ItemId, MarkKind, MarkUpdate, MarkVersion};
use rusqlite::{OptionalExtension as _, params};

use super::{Store, set_favorite, set_rating, set_unfinished};

fn nanos(t: SystemTime) -> Result<i64> {
    Ok(t.duration_since(UNIX_EPOCH)?.as_nanos().try_into()?)
}

/// Advance even on a repeated edit. Metadata discovery never writes a revision.
pub(super) fn change(db: &Store, item: ItemId, kind: MarkKind, write: impl FnOnce() -> Result<()>) -> Result<()> {
    let tx = super::alone(db)?;
    write()?;
    db.sql
        .prepare_cached(
            "INSERT INTO mark_revision(item_id, kind, revision, recorded_ns)
         SELECT id, ?2, 1, ?3 FROM item WHERE id = ?1
         ON CONFLICT(item_id, kind) DO UPDATE SET revision = revision + 1, recorded_ns = excluded.recorded_ns",
        )?
        .execute(params![item, kind as u8, nanos(SystemTime::now())?])?;
    if let Some(tx) = tx {
        tx.commit()?;
    }
    Ok(())
}

pub fn mark_revisions(db: &Store) -> Result<HashMap<(ItemId, MarkKind), i64>> {
    let mut st = db.sql.prepare("SELECT item_id, kind, revision FROM mark_revision")?;
    let rows = st.query_map([], |r| {
        let kind = match r.get::<_, u8>(1)? {
            0 => MarkKind::Stars,
            1 => MarkKind::Position,
            2 => MarkKind::Favorite,
            _ => return Err(rusqlite::Error::InvalidQuery),
        };
        Ok(((r.get(0)?, kind), r.get(2)?))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn mark_version(db: &Store, item: ItemId, kind: MarkKind) -> Result<Option<MarkVersion>> {
    let library = db.library_id().context("library needs migration")?;
    let sql = "SELECT size, mtime, mtime_ns, IFNULL(revision, 0)
               FROM item LEFT JOIN mark_revision ON item_id = id AND mark_revision.kind = ?2
               WHERE id = ?1";
    Ok(db
        .sql
        .prepare_cached(sql)?
        .query_row(params![item, kind as u8], |r| {
            Ok(MarkVersion {
                library,
                item,
                kind,
                size: r.get::<_, i64>(0)? as u64,
                mtime: r.get::<_, i64>(1)? as u64,
                mtime_ns: r.get(2)?,
                revision: r.get(3)?,
            })
        })
        .optional()?)
}

/// A local playback observation is new input even if the library was read
/// hours ago. Use the revision that preceded the observation, never one
/// written while it waited in the saver. The subsequent compare and write
/// catches any race after this read. Both processes use the same host clock.
pub fn position_at(db: &Store, expected: MarkVersion, observed: SystemTime) -> Result<MarkVersion> {
    anyhow::ensure!(expected.kind == MarkKind::Position, "expected a position");
    let revision = db
        .sql
        .query_row(
            "SELECT revision FROM mark_revision WHERE item_id = ?1 AND kind = ?2 AND recorded_ns < ?3",
            params![expected.item, MarkKind::Position as u8, nanos(observed)?],
            |r| r.get(0),
        )
        .optional()?
        .unwrap_or(expected.revision);
    Ok(MarkVersion { revision, ..expected })
}

/// Compare and write under the same lock. Return the current version in
/// a typed Conflict so a caller can refresh instead of retrying blindly.
pub fn update_mark(db: &Store, expected: MarkVersion, edit: MarkUpdate) -> Result<MarkVersion> {
    let tx = db.immediate()?;
    let id = expected.item;
    let current = mark_version(&tx, id, edit.kind())?;
    if current != Some(expected) {
        return Err(Conflict { current }.into());
    }
    match edit {
        MarkUpdate::Stars(s) => set_rating(&tx, id, s.value())?,
        MarkUpdate::Favorite(on) => set_favorite(&tx, id, on)?,
        MarkUpdate::Position(w) => super::places::save_position(&tx, id, &w, true)?,
        MarkUpdate::Unfinished => set_unfinished(&tx, id)?,
    }
    tx.commit()?;
    Ok(MarkVersion { revision: expected.revision + 1, ..expected })
}
