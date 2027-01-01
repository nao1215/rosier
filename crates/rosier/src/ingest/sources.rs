//! The folders of the library, added and taken out by the user.

use crate::library::Library;
use crate::private_mode::PrivateMode;

impl crate::ingest::Ingest {}

/// What the log says for the file at `path`. Nothing seen in private mode is named there.
pub(crate) fn name_in_log(private: &PrivateMode, lib: &Library, path: &std::path::Path) -> String {
    if private.on() || private.in_private_source(lib, path) {
        "a private file".into()
    } else {
        path.display().to_string()
    }
}
