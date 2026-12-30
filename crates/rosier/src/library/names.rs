//! What the folders of the library are called.

use std::path::{Path, PathBuf};

use crate::db::Source;

/// Folder title as the user thinks of it, relative to its source, or the
/// source's own name for files at the source root.
pub fn folder_title(dir: &Path, sources: &[Source]) -> String {
    for s in sources {
        if let Ok(rel) = dir.strip_prefix(&s.path) {
            let name = source_name(s);
            return if rel.as_os_str().is_empty() { name } else { format!("{name} / {}", rel.display()) };
        }
    }
    dir.display().to_string()
}

/// The folders from `dir`'s source down to `dir`, each with its name, for
/// the breadcrumb. A folder outside every source is one step.
pub fn folder_crumbs(dir: &Path, sources: &[Source]) -> Vec<(String, PathBuf)> {
    let Some((s, rel)) = sources.iter().find_map(|s| Some((s, dir.strip_prefix(&s.path).ok()?))) else {
        return vec![(dir.display().to_string(), dir.to_path_buf())];
    };
    let mut path = s.path.clone();
    let mut crumbs = vec![(source_name(s), path.clone())];
    for part in rel.components() {
        path.push(part);
        crumbs.push((part.as_os_str().to_string_lossy().into_owned(), path.clone()));
    }
    crumbs
}

pub fn source_name(s: &Source) -> String {
    s.path.file_name().map_or_else(|| s.path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_titles_are_relative_to_their_source() {
        let s = vec![Source { id: 1, path: std::path::PathBuf::from("/media/Pictures") }];
        assert_eq!(folder_title(Path::new("/media/Pictures"), &s), "Pictures");
        assert_eq!(folder_title(Path::new("/media/Pictures/2024/Trip"), &s), "Pictures / 2024/Trip");
        assert_eq!(folder_title(Path::new("/elsewhere"), &s), "/elsewhere");
    }

    #[test]
    fn folder_crumbs_lead_from_the_source_down() {
        let s = vec![Source { id: 1, path: PathBuf::from("/media/Pictures") }];
        let names = |dir: &str| folder_crumbs(Path::new(dir), &s);
        assert_eq!(names("/media/Pictures"), vec![("Pictures".into(), PathBuf::from("/media/Pictures"))]);
        assert_eq!(
            names("/media/Pictures/2024/Trip"),
            vec![
                ("Pictures".into(), PathBuf::from("/media/Pictures")),
                ("2024".into(), PathBuf::from("/media/Pictures/2024")),
                ("Trip".into(), PathBuf::from("/media/Pictures/2024/Trip")),
            ]
        );
        assert_eq!(names("/elsewhere"), vec![("/elsewhere".into(), PathBuf::from("/elsewhere"))]);
    }
}
