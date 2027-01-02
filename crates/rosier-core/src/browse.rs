//! Remote library policy. Paths never leave the use case.
use std::net::IpAddr;
use std::path::{Path, PathBuf};

use crate::{
    Source, SourceId,
    access::{Credential, Refusal},
};

pub struct Visibility {
    pub granted: Vec<Source>,
    pub excluded: Vec<PathBuf>,
}

impl Visibility {
    /// Every nested source is a boundary. Its rows must carry its own
    /// granted source identity, even when its parent is also granted.
    pub fn allows(&self, source: SourceId, path: &Path) -> bool {
        !self.excluded.iter().any(|p| path.starts_with(p))
            && self
                .granted
                .iter()
                .filter(|s| path.starts_with(&s.path))
                .max_by_key(|s| s.path.components().count())
                .is_some_and(|s| source == s.id && path != s.path)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Image,
    Video,
    Book,
}

#[derive(Debug)]
pub struct Filter {
    pub source: Option<String>,
    pub kind: Option<Kind>,
    pub favorite: Option<bool>,
    pub min_stars: Option<u8>,
    pub tag: Option<String>,
    pub query: Option<String>,
    pub limit: usize,
}

pub enum Read {
    Items { filter: Filter, cursor: Option<String> },
    Detail(String),
    Invalid,
}

#[derive(Debug)]
pub struct Item {
    pub id: String,
    pub source: String,
    pub version: String,
    pub title: String,
    pub kind: Kind,
    pub favorite: bool,
    pub stars: u8,
    pub tags: Vec<String>,
    pub etag: String,
}

impl Filter {
    pub fn matches(&self, item: &Item) -> bool {
        self.source.as_ref().is_none_or(|id| id == &item.source)
            && self.kind.is_none_or(|kind| kind == item.kind)
            && self.favorite.is_none_or(|heart| heart == item.favorite)
            && self.min_stars.is_none_or(|stars| stars <= item.stars)
            && self.tag.as_ref().is_none_or(|tag| item.tags.contains(tag))
            && self.query.as_ref().is_none_or(|q| {
                std::iter::once(&item.title).chain(&item.tags).any(|s| s.to_lowercase().contains(&q.to_lowercase()))
            })
    }
}

pub struct Page {
    pub items: Vec<Item>,
    pub next: Option<String>,
}

pub trait Browse: Send + Sync {
    fn read(&self, source: IpAddr, credential: Credential, request: Read) -> Result<Page, Refusal>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_ancestor_grant_does_not_promote_descendants_or_their_rows() {
        let mut scope = Visibility {
            granted: vec![Source { id: 1, path: "a".into() }],
            excluded: vec!["a/private".into(), "a/nested".into()],
        };
        assert!(scope.allows(1, Path::new("a/private-not/x")));
        for (id, path) in [(1, "a/private/x"), (1, "a/nested/x"), (2, "a/nested/x"), (1, "elsewhere/x")] {
            assert!(!scope.allows(id, Path::new(path)));
        }
        scope.excluded.pop();
        scope.granted.push(Source { id: 2, path: "a/nested".into() });
        assert!(!scope.allows(1, Path::new("a/nested/x")));
        assert!(scope.allows(2, Path::new("a/nested/x")));
    }
}
