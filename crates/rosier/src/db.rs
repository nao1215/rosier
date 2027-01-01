//! Desktop policy and conversions for the shared local library.

use crate::saved;
use anyhow::Result;
use std::path::Path;

pub mod boards;
mod scan;
#[cfg(test)]
pub(crate) mod tests;

pub use rosier_core::{Source, Watch};
#[cfg(any(test, feature = "devtools"))]
pub use rosier_store::present_items;
#[cfg(test)]
pub use rosier_store::{Look, set_shift, write_look};
pub use rosier_store::{
    Marked, Stamp, Store, SyncStats, add_file, add_source, add_source_in, bookmarks, change_shift, change_tags,
    check_version, clean, counts, crops, empty_log, excluded_here, favorites, folders_in_case, folders_moved,
    forget_private_source, forget_private_sources, forget_private_tag, forget_prompts, heat, hidden_items, initialize,
    layouts, loops, marked, most_watched, open, open_read_only, path_of, private_elsewhere, private_tags, prompts,
    ratings, recent, removal_counts, remove_source, same_but_case, same_set, set_bookmark, set_crop,
    set_duration_if_unchanged, set_excluded, set_favorite, set_heat, set_hidden_item, set_layout, set_loop,
    set_position, set_prompt_if_unchanged, set_rating, set_recent, set_shape_if_unchanged, set_taken_if_unchanged,
    set_turn, set_unfinished, shapes, shifts, source_counts, source_of, sources, stamp, tags, taken, turns, version_of,
    visible_item, visible_items, watch,
};
pub use scan::sync_source;
#[cfg(test)]
pub(crate) use scan::{look, sync_source_with};

/// A first run at the default location can start a library. Never replace a
/// configured library when its disk is unavailable or its path was mistyped.
pub fn first_run(path: &Path) -> Result<()> {
    anyhow::ensure!(
        std::env::var_os("ROSIER_DB").is_none(),
        "configured library is missing at {}. Run rosier init to create it",
        path.display()
    );
    initialize(path)?;
    Ok(())
}

/// Leave out a saved search whose filters this viewer does not recognize.
pub fn searches(conn: &Store) -> Result<Vec<saved::Search>> {
    use crate::filters::{KindFilter, Orientation};
    let kinds = [KindFilter::All, KindFilter::Photos, KindFilter::Videos, KindFilter::Books];
    let orientations = [Orientation::All, Orientation::Tall, Orientation::Wide, Orientation::Square];
    rosier_store::searches(conn, |s| {
        Some(saved::Search {
            name: s.name,
            text: s.text,
            kind: *kinds.get(s.kind as usize)?,
            orientation: *orientations.get(s.orientation as usize)?,
            used: s.used,
        })
    })
}

pub fn change_searches(conn: &Store, change: &saved::Change) -> Result<()> {
    use rosier_store::{Search, SearchChange};
    use saved::Change;
    fn row(s: &saved::Search) -> Search<&str> {
        Search { name: &s.name, text: &s.text, kind: s.kind as u32, orientation: s.orientation as u32, used: s.used }
    }
    rosier_store::change_searches(
        conn,
        match change {
            Change::New(s) => SearchChange::New(row(s)),
            Change::Delete(s) => SearchChange::Delete(row(s)),
            Change::Used(s, at) => SearchChange::Used(row(s), *at),
            Change::Rename { search, to } => SearchChange::Rename { search: row(search), to },
        },
    )
}
