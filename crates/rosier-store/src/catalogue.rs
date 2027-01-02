//! Project only the fields needed for a remote read. The caller releases the
//! transaction before any path is opened.
use std::collections::HashMap;
use std::path::PathBuf;

use anyhow::Result;
use rosier_core::{SourceId, browse::Kind};

use crate::Transaction;

pub struct Candidate {
    pub id: i64,
    pub path: PathBuf,
    pub kind: Kind,
    pub size: u64,
    pub mtime: i64,
    pub nanos: i64,
    pub favorite: bool,
    pub stars: u8,
    pub tags: Vec<String>,
    pub revisions: [i64; 3],
}

pub fn candidates(db: &Transaction<'_>, source: SourceId) -> Result<Vec<Candidate>> {
    let mut tags: HashMap<i64, Vec<String>> = HashMap::new();
    let mut st = db.sql.prepare(
        "SELECT it.item_id, t.name FROM item_tag it JOIN tag t ON t.name=it.tag
         JOIN item i ON i.id=it.item_id WHERE t.private=0 AND i.source_id=?1
         ORDER BY t.name",
    )?;
    for tag in st.query_map([source], |r| Ok((r.get(0)?, r.get(1)?)))? {
        let (id, name) = tag?;
        tags.entry(id).or_default().push(name);
    }
    let mut st = db.sql.prepare(
        "SELECT i.id,i.path,i.kind,i.size,i.mtime,i.mtime_ns,ifnull(r.stars,0),
                EXISTS (SELECT 1 FROM playlist_item pi JOIN playlist p ON p.id=pi.playlist_id
                        WHERE p.name='favorites' AND pi.item_id=i.id),
                ifnull(a.revision,0),ifnull(b.revision,0),ifnull(c.revision,0)
         FROM item i JOIN source s ON s.id=i.source_id
         LEFT JOIN rating r ON r.item_id=i.id
         LEFT JOIN mark_revision a ON a.item_id=i.id AND a.kind=0
         LEFT JOIN mark_revision b ON b.item_id=i.id AND b.kind=1
         LEFT JOIN mark_revision c ON c.item_id=i.id AND c.kind=2
         WHERE s.id=?1 AND s.private=0 AND i.missing=0 AND i.kind BETWEEN 0 AND 2
               AND NOT EXISTS (SELECT 1 FROM hidden_item WHERE item_id=i.id)",
    )?;
    let rows = st.query_map([source], |r| {
        let id = r.get(0)?;
        Ok(Candidate {
            id,
            path: crate::blob_path(r.get(1)?),
            kind: match r.get::<_, u8>(2)? {
                1 => Kind::Video,
                2 => Kind::Book,
                _ => Kind::Image,
            },
            size: r.get::<_, i64>(3)? as u64,
            mtime: r.get(4)?,
            nanos: r.get(5)?,
            stars: r.get(6)?,
            favorite: r.get(7)?,
            tags: tags.remove(&id).unwrap_or_default(),
            revisions: [r.get(8)?, r.get(9)?, r.get(10)?],
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}
