//! File name extensions, as every reader of media files compares them.

use std::path::Path;

/// A JPEG's extensions: .jfif is what browsers on Windows long saved
/// downloads as, and .jpe an old short form.
pub(crate) const JPEG: [&str; 4] = ["jpg", "jpeg", "jpe", "jfif"];

/// The extension of `path` in lower case.
pub(crate) fn ext_lower(path: &Path) -> Option<String> {
    Some(path.extension()?.to_str()?.to_ascii_lowercase())
}
