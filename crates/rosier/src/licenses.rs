//! The licenses of what rosier is built from, for the settings window.
//!
//! `packaging/app-licenses.py` writes them ahead into one packed file. It is
//! part of the program, so they are there without a network and however rosier
//! was installed.

use serde_json::Value;

/// The packed file. It is unpacked only when the licenses are asked for.
const PACKED: &[u8] = include_bytes!("../assets/licenses.json.gz");

/// What a library is for. The list shows them in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    /// Reads or plays pictures and videos.
    Media,
    Icons,
    /// A Rust crate.
    Crate,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Library {
    pub name: String,
    /// Empty for one that is not a crate.
    pub version: String,
    /// Its license by the SPDX name, such as "MIT".
    pub license: String,
    pub group: Group,
    /// Its texts, by their place in `Licenses::texts`.
    texts: Vec<usize>,
}

pub struct Licenses {
    pub libraries: Vec<Library>,
    /// Each license text once, with the name of the license.
    texts: Vec<(String, String)>,
}

impl Licenses {
    /// Unpacks the licenses. None if the file is broken, which the tests rule
    /// out.
    ///
    /// libmpv and FFmpeg are among them on Windows and macOS only, where they
    /// come with rosier.
    pub fn load() -> Option<Self> {
        Self::read(&unpack()?, cfg!(any(windows, target_os = "macos")))
    }

    fn read(all: &Value, bundled: bool) -> Option<Self> {
        let word = |v: &Value, k: &str| v[k].as_str().unwrap_or_default().to_string();
        let library = |v: &Value, group| Library {
            name: word(v, "name"),
            version: word(v, "version"),
            license: word(v, "license"),
            group,
            texts: v["texts"].as_array().into_iter().flatten().filter_map(|n| Some(n.as_u64()? as usize)).collect(),
        };
        let mut libraries = Vec::new();
        for v in all["libraries"].as_array()? {
            match v["group"].as_str()? {
                "bundled" if !bundled => {}
                "icons" => libraries.push(library(v, Group::Icons)),
                _ => libraries.push(library(v, Group::Media)),
            }
        }
        libraries.extend(all["crates"].as_array()?.iter().map(|v| library(v, Group::Crate)));
        let texts = all["texts"].as_array()?.iter().map(|v| (word(v, "name"), word(v, "text"))).collect();
        Some(Licenses { libraries, texts })
    }

    /// The libraries whose name has `words` in it, by their place in
    /// `libraries`. All of them for no words.
    pub fn named(&self, words: &str) -> Vec<usize> {
        let words = words.trim().to_lowercase();
        let named = |l: &Library| l.name.to_lowercase().contains(&words);
        (0..self.libraries.len()).filter(|&i| named(&self.libraries[i])).collect()
    }

    /// The license texts of `library`, line by line.
    pub fn lines(&self, library: &Library) -> Vec<String> {
        let mut lines = Vec::new();
        for (k, (name, text)) in library.texts.iter().filter_map(|&n| self.texts.get(n)).enumerate() {
            if k > 0 {
                lines.extend([String::new(), format!("---- {name} ----"), String::new()]);
            }
            // A form feed is a page break for a printer.
            lines.extend(text.lines().map(|l| l.replace('\t', "    ").replace('\u{c}', "")));
        }
        lines
    }
}

fn unpack() -> Option<Value> {
    // A gzip file ends with the length of what it holds.
    let length = u32::from_le_bytes(*PACKED.last_chunk::<4>()?) as usize;
    let mut text = vec![0; length];
    let got = libdeflater::Decompressor::new().gzip_decompress(PACKED, &mut text).ok()?;
    serde_json::from_slice(&text[..got]).ok()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    /// "name version" of every crate from a registry in Cargo.lock.
    fn locked() -> BTreeSet<String> {
        let field = |block: &str, name: &str| {
            let line = block.lines().find_map(|l| l.strip_prefix(name)?.strip_prefix(" = \""))?;
            Some(line.trim_end_matches('"').to_string())
        };
        include_str!("../../../Cargo.lock")
            .split("[[package]]")
            .filter(|block| field(block, "source").is_some())
            .filter_map(|block| Some(format!("{} {}", field(block, "name")?, field(block, "version")?)))
            .collect()
    }

    /// A crate that came, went or changed its version since the file was
    /// written has the wrong license in it, or none.
    #[test]
    fn the_file_and_cargo_lock_have_the_same_crates() {
        let all = unpack().unwrap();
        let mut listed: BTreeSet<String> =
            all["left_out"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect();
        let licenses = Licenses::read(&all, true).unwrap();
        let crates = licenses.libraries.iter().filter(|l| l.group == Group::Crate);
        listed.extend(crates.map(|l| format!("{} {}", l.name, l.version)));
        let locked = locked();
        assert!(locked.len() > 500, "Cargo.lock is read");
        let new: Vec<_> = locked.difference(&listed).collect();
        let gone: Vec<_> = listed.difference(&locked).collect();
        assert!(
            new.is_empty() && gone.is_empty(),
            "run packaging/app-licenses.py. Not in assets/licenses.json.gz: {new:?}. No longer in Cargo.lock: {gone:?}"
        );
    }

    #[test]
    fn every_library_has_a_license_and_its_text() {
        let licenses = Licenses::read(&unpack().unwrap(), true).unwrap();
        for l in &licenses.libraries {
            assert!(!l.name.is_empty() && !l.license.is_empty(), "{l:?}");
            assert!(licenses.lines(l).iter().map(String::len).sum::<usize>() > 100, "{l:?}");
        }
    }

    /// libmpv and FFmpeg come first where rosier carries them, with where
    /// their source is, and are left out elsewhere.
    #[test]
    fn the_bundled_libraries_are_listed_only_where_they_come_with_rosier() {
        let all = unpack().unwrap();
        let first = |bundled| {
            let l = Licenses::read(&all, bundled).unwrap();
            l.libraries.iter().take(3).map(|l| l.name.clone()).collect::<Vec<_>>()
        };
        assert_eq!(first(true), ["FFmpeg", "libmpv", "libjpeg-turbo"]);
        assert_eq!(first(false), ["libjpeg-turbo", "libwebp", "ArtCNN"]);
        let l = Licenses::read(&all, true).unwrap();
        for library in &l.libraries[..2] {
            let text = l.lines(library).join("\n");
            for part in ["mpv-winbuild-cmake", "LIBRARIES.txt", "GNU GENERAL PUBLIC LICENSE"] {
                assert!(text.contains(part), "{part} for {}", library.name);
            }
        }
        let bundled = Licenses::load().is_some_and(|l| l.libraries[0].name == "FFmpeg");
        assert_eq!(bundled, cfg!(any(windows, target_os = "macos")));
    }

    #[test]
    fn libraries_are_found_by_a_part_of_their_name() {
        let l = Licenses::read(&unpack().unwrap(), false).unwrap();
        let names = |words: &str| l.named(words).into_iter().map(|i| l.libraries[i].name.as_str()).collect::<Vec<_>>();
        assert!(names(" WebP ").contains(&"libwebp") && names("webp").contains(&"libwebp-sys"));
        assert!(names("no such library").is_empty());
        assert_eq!(names("").len(), l.libraries.len());
    }
}
