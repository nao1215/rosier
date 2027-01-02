//! All remote reads go through this policy, including counts implicit in a
//! page, HEAD, validators and searches. No persistent result or media cache.
use std::collections::BTreeMap;
use std::net::IpAddr;
use std::path::Path;

use anyhow::{Context as _, Result, ensure};
use data_encoding::BASE64URL_NOPAD as B64;
use rosier_core::access::{Access as _, Action, Credential, Refusal, Session};
use rosier_core::browse::{Browse, Filter, Item, Page, Read, Visibility};
use rosier_store::{self as store, catalogue::Candidate};
use subtle::ConstantTimeEq as _;

use crate::auth::{Auth, refusal};
use crate::files::{Identity, Root};
use crate::owner::{digest, keys, now};

fn opaque(key: &[u8; 32], purpose: &[u8], value: &str) -> String {
    B64.encode(&digest(key, purpose, value.as_bytes()))
}

fn label(s: &str, max: usize) -> bool {
    !s.is_empty() && s.chars().count() <= max && !s.chars().any(|c| c.is_control() || c == '/' || c == '\\')
}

fn tag(s: &str) -> bool {
    !s.is_empty() && s.chars().count() <= 60 && !s.chars().any(char::is_control)
}

fn item(key: &[u8; 32], source: &str, row: Candidate, stamp: Identity) -> Option<Item> {
    let title = row.path.file_name()?.to_string_lossy();
    if !label(&title, 1024) || stamp.size != row.size || stamp.modified != (row.mtime, row.nanos) {
        return None;
    }
    let id = opaque(key, b"item", &format!("{source}:{}:{stamp:?}", row.id));
    let version = opaque(key, b"content", &format!("{id}:{stamp:?}"));
    let mut item = Item {
        id,
        source: source.to_owned(),
        version,
        title: title.into_owned(),
        kind: row.kind,
        favorite: row.favorite,
        stars: row.stars,
        // A tag may have any punctuation the desktop allows, such as travel/2026.
        tags: row.tags.into_iter().filter(|s| tag(s)).take(256).collect(),
        etag: String::new(),
    };
    let tag = opaque(key, b"etag", &format!("{item:?}{:?}", row.revisions));
    item.etag = format!("\"{tag}\"");
    Some(item)
}

fn page(
    key: &[u8; 32],
    session: &str,
    filter: &Filter,
    cursor: Option<&str>,
    mut items: Vec<Item>,
    now: i64,
) -> Result<Page, Refusal> {
    items.retain(|i| filter.matches(i));
    items.sort_unstable_by(|a, b| (&a.title, &a.id).cmp(&(&b.title, &b.id)));
    let snapshot = items.iter().map(|i| i.etag.as_str()).collect::<String>();
    let binding = opaque(key, b"snapshot", &format!("{session}:{filter:?}:{snapshot}"));
    let make = |at: i64, index: usize| {
        let text = format!("{at}_{index}");
        let tag = opaque(key, b"cursor", &format!("{binding}:{text}"));
        format!("{text}_{tag}")
    };
    let (at, start) = if let Some(value) = cursor {
        let mut parts = value.split('_');
        let at = parts.next().and_then(|s| s.parse::<i64>().ok()).ok_or(Refusal::Stale)?;
        let index = parts.next().and_then(|s| s.parse::<usize>().ok()).ok_or(Refusal::Stale)?;
        if at > now
            || at <= now - 300
            || index >= items.len()
            || !bool::from(make(at, index).as_bytes().ct_eq(value.as_bytes()))
        {
            return Err(Refusal::Stale);
        }
        (at, index)
    } else {
        (now, 0)
    };
    let end = (start + filter.limit).min(items.len());
    let next = (end < items.len()).then(|| make(at, end));
    Ok(Page { items: items.drain(start..end).collect(), next })
}

impl Auth {
    fn protected(&self, path: &Path) -> bool {
        let db = &self.library.path;
        path == self.library.config
            || path == db
            || path.file_name().is_none_or(|n| {
                let name = n.to_string_lossy();
                name.starts_with("rosier-before-") || name.ends_with(".bak")
            })
            || ["-wal", "-shm", "-journal", ".owner.json", ".shares.json", ".server-status.json"]
                .iter()
                .any(|suffix| path == crate::local::beside(db, suffix))
    }

    fn visible(&self, session: &Session, credential: &Credential, request: &Read) -> Result<Result<Page, Refusal>> {
        let db = store::open_read_only(&self.library.path)?;
        ensure!(db.library_id() == Some(session.library), "library changed");
        let (revision, roots) = self.library.grants()?;
        let before = db.data_version()?;
        let tx = db.transaction()?;
        let owner = store::server::owner(&tx)?.context("owner missing")?;
        let private = store::private_elsewhere(&tx, &[])?;
        let mut scope = Visibility { granted: Vec::new(), excluded: store::excluded_here(&tx, &[])? };
        let mut rows = BTreeMap::new();
        for source in store::sources(&tx)? {
            if roots.contains_key(&source.id) && !private.contains(&source.path) {
                rows.insert(source.id, store::catalogue::candidates(&tx, source.id)?);
                scope.granted.push(source);
            } else {
                scope.excluded.push(source.path);
            }
        }
        drop(tx);
        let key = keys(&self.library.path, &owner)?.key;
        let mut items = Vec::new();
        let mut valid_source = false;
        for source in &scope.granted {
            if scope.excluded.iter().any(|p| source.path.starts_with(p)) {
                continue;
            }
            let root: &Root = &roots[&source.id];
            let Some(dir) = root.open(&source.path) else { continue };
            let public = opaque(&key, b"source", &format!("{}:{}", session.library, source.id));
            if let Read::Items { filter, .. } = request
                && filter.source.as_ref().is_some_and(|s| s != &public)
            {
                continue;
            }
            valid_source = true;
            let Some(index) = self.library.index(source.id)? else { continue };
            for row in rows.remove(&source.id).unwrap_or_default() {
                if !scope.allows(source.id, &row.path) || self.protected(&row.path) {
                    continue;
                }
                let Some(&stamp) = index.get(&row.path) else { continue };
                if dir.inspect(&row.path) != Some(stamp) {
                    continue;
                }
                if let Some(item) = item(&key, &public, row, stamp) {
                    items.push(item);
                }
            }
            if !root.matches(&source.path) {
                return Ok(Err(Refusal::Unavailable));
            }
        }
        let result = match request {
            Read::Invalid => Err(Refusal::Invalid),
            Read::Detail(id) => items
                .into_iter()
                .find(|i| &i.id == id)
                .map(|i| Page { items: vec![i], next: None })
                .ok_or(Refusal::Unavailable),
            Read::Items { filter, .. } if filter.source.is_some() && !valid_source => Err(Refusal::Unavailable),
            Read::Items { filter, cursor } => page(&key, &session.id, filter, cursor.as_deref(), items, now()?),
        };
        if !self.active(&db, credential, &session.id)? {
            return Ok(Err(Refusal::Unauthenticated));
        }
        if db.data_version()? != before || self.library.grants()?.0 != revision {
            return Ok(Err(Refusal::Busy));
        }
        Ok(result)
    }
}

impl Browse for Auth {
    fn read(&self, source: IpAddr, credential: Credential, request: Read) -> Result<Page, Refusal> {
        let Ok(_slot) = self.reading.try_lock() else { return Err(Refusal::Busy) };
        for _ in 0..3 {
            let session = self.session(source, Action::Current(credential.clone()))?;
            let result = self.visible(&session, &credential, &request).map_err(refusal)?;
            if !matches!(result, Err(Refusal::Busy)) {
                return result;
            }
        }
        Err(Refusal::Busy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tag_keeps_its_punctuation_but_not_control_characters() {
        assert!(tag("travel/2026") && tag(r"a\b") && tag("旅行"));
        assert!(!tag("") && !tag("a\nb") && !tag(&"x".repeat(61)));
    }

    #[test]
    fn cursor_uses_the_original_deadline() {
        let filter =
            Filter { limit: 1, query: None, kind: None, source: None, favorite: None, min_stars: None, tag: None };
        let list = |cursor, at| {
            let rows = (0..3)
                .map(|i| Item {
                    id: i.to_string(),
                    source: "s".into(),
                    version: "v".into(),
                    title: "photo".into(),
                    kind: rosier_core::browse::Kind::Image,
                    favorite: false,
                    stars: 0,
                    tags: vec![],
                    etag: format!("\"{i}\""),
                })
                .collect();
            page(&[0; 32], "session", &filter, cursor, rows, at)
        };
        let first = list(None, 100).unwrap();
        let second = list(first.next.as_deref(), 399).unwrap();
        assert_eq!(second.items[0].id, "1");
        assert!(matches!(list(second.next.as_deref(), 400), Err(Refusal::Stale)));
    }
}
