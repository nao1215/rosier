//! Finder's color tags on folders (macOS). Finder keeps a folder's tags in
//! an extended attribute: a property list of strings such as "Red\n6", the
//! tag's name and, after the line break, its color. The color of the last
//! one is also kept as the folder's label, in its Finder info.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

/// A Finder tag color, numbered as Finder stores it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TagColor {
    Gray = 1,
    Green,
    Purple,
    Blue,
    Yellow,
    Red,
    Orange,
}

impl TagColor {
    /// In the order Finder lists them.
    pub const ALL: [TagColor; 7] = [
        TagColor::Red,
        TagColor::Orange,
        TagColor::Yellow,
        TagColor::Green,
        TagColor::Blue,
        TagColor::Purple,
        TagColor::Gray,
    ];

    /// The name Finder gives the color's tag in US English.
    pub fn english_name(self) -> &'static str {
        match self {
            TagColor::Gray => "Gray",
            TagColor::Green => "Green",
            TagColor::Purple => "Purple",
            TagColor::Blue => "Blue",
            TagColor::Yellow => "Yellow",
            TagColor::Red => "Red",
            TagColor::Orange => "Orange",
        }
    }

    /// The name of the color's own tag, as Finder shows it in the system's
    /// language.
    pub fn standard_name(self) -> String {
        #[cfg(target_os = "macos")]
        if let Some(mut labels) = native::file_labels().filter(|labels| labels.len() >= 8) {
            return labels.swap_remove(self as usize);
        }
        self.english_name().to_string()
    }

    /// The name and color of one stored tag; none for a tag without a
    /// color.
    fn of_tag(tag: &str) -> Option<(&str, TagColor)> {
        let (name, number) = tag.rsplit_once('\n')?;
        let color = match number {
            "1" => TagColor::Gray,
            "2" => TagColor::Green,
            "3" => TagColor::Purple,
            "4" => TagColor::Blue,
            "5" => TagColor::Yellow,
            "6" => TagColor::Red,
            "7" => TagColor::Orange,
            _ => return None,
        };
        Some((name, color))
    }
}

/// The name of one stored tag, without its color.
fn name_of(tag: &str) -> &str {
    tag.rsplit_once('\n').map_or(tag, |(name, _)| name)
}

/// What the folders' Finder tags say.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FolderTags {
    /// The tag colors of each folder that has any, in the folder's order,
    /// each color once.
    pub colors: HashMap<PathBuf, Vec<TagColor>>,
    /// The tag names of each folder that has tags.
    pub names: HashMap<PathBuf, Vec<String>>,
}

/// Reads the tags of `folders` from the disk: call it off the UI thread.
pub fn of_folders(folders: &[PathBuf]) -> FolderTags {
    let mut found = FolderTags::default();
    for folder in folders {
        let tags = stored_tags(folder);
        if tags.is_empty() {
            continue;
        }
        let colors = colors(&tags);
        if !colors.is_empty() {
            found.colors.insert(folder.clone(), colors);
        }
        found.names.insert(folder.clone(), tags.iter().map(|t| name_of(t).to_string()).collect());
    }
    found
}

fn colors(tags: &[String]) -> Vec<TagColor> {
    let mut colors = Vec::new();
    for (_, c) in tags.iter().filter_map(|t| TagColor::of_tag(t)) {
        if !colors.contains(&c) {
            colors.push(c);
        }
    }
    colors
}

/// `tags` with the tag `name` of `color` on or off. Other tags, those of
/// that color under other names included, stay as they are.
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
fn with_tag(mut tags: Vec<String>, color: TagColor, name: &str, on: bool) -> Vec<String> {
    if !on {
        tags.retain(|t| name_of(t) != name);
    } else if !tags.iter().any(|t| name_of(t) == name) {
        tags.push(format!("{name}\n{}", color as u8));
    }
    tags
}

/// The label color number Finder keeps for `tags`: that of the last tag
/// with a color, 0 for none.
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
fn label_of(tags: &[String]) -> u8 {
    tags.iter().rev().find_map(|t| TagColor::of_tag(t)).map_or(0, |(_, c)| c as u8)
}

/// Puts the tag `name` of `color` on the folder `dir`, or takes it off, and
/// sets the folder's label to match. A tag list rosier cannot read is left
/// as it is.
#[cfg(target_os = "macos")]
pub fn set_tag(dir: &Path, color: TagColor, name: &str, on: bool) -> io::Result<()> {
    let tags = match attribute(dir, TAGS)? {
        Some(data) => tag_list(&data).ok_or_else(|| io::Error::other("its Finder tags are not a list of names"))?,
        None => Vec::new(),
    };
    let new = with_tag(tags.clone(), color, name, on);
    if new != tags {
        write_tags(dir, &new)?;
    }
    set_label(dir, label_of(&new))
}

#[cfg(not(target_os = "macos"))]
pub fn set_tag(_: &Path, _: TagColor, _: &str, _: bool) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(target_os = "macos")]
fn stored_tags(path: &Path) -> Vec<String> {
    attribute(path, TAGS).ok().flatten().and_then(|data| tag_list(&data)).unwrap_or_default()
}

#[cfg(not(target_os = "macos"))]
fn stored_tags(_: &Path) -> Vec<String> {
    Vec::new()
}

#[cfg(target_os = "macos")]
const TAGS: &std::ffi::CStr = c"com.apple.metadata:_kMDItemUserTags";

#[cfg(target_os = "macos")]
const FINDER_INFO: &std::ffi::CStr = c"com.apple.FinderInfo";

#[cfg(target_os = "macos")]
fn c_path(path: &Path) -> io::Result<std::ffi::CString> {
    use std::os::unix::ffi::OsStrExt;
    std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(io::Error::other)
}

/// The bytes of the attribute `name`; none when the file has no such
/// attribute.
#[cfg(target_os = "macos")]
fn attribute(path: &Path, name: &std::ffi::CStr) -> io::Result<Option<Vec<u8>>> {
    let path = c_path(path)?;
    // SAFETY: both names are NUL-terminated; a null buffer asks for the size.
    let size = unsafe { libc::getxattr(path.as_ptr(), name.as_ptr(), std::ptr::null_mut(), 0, 0, 0) };
    if size < 0 {
        let err = io::Error::last_os_error();
        return if err.raw_os_error() == Some(libc::ENOATTR) { Ok(None) } else { Err(err) };
    }
    let mut data = vec![0u8; size.unsigned_abs()];
    // SAFETY: `data` holds `data.len()` writable bytes.
    let read = unsafe { libc::getxattr(path.as_ptr(), name.as_ptr(), data.as_mut_ptr().cast(), data.len(), 0, 0) };
    if read < 0 {
        return Err(io::Error::last_os_error());
    }
    data.truncate(read.unsigned_abs());
    Ok(Some(data))
}

#[cfg(target_os = "macos")]
fn set_attribute(path: &Path, name: &std::ffi::CStr, data: &[u8]) -> io::Result<()> {
    let path = c_path(path)?;
    // SAFETY: NUL-terminated names and a buffer of the given length.
    if unsafe { libc::setxattr(path.as_ptr(), name.as_ptr(), data.as_ptr().cast(), data.len(), 0, 0) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Removes the attribute `name`; one already gone is fine.
#[cfg(target_os = "macos")]
fn remove_attribute(path: &Path, name: &std::ffi::CStr) -> io::Result<()> {
    let path = c_path(path)?;
    // SAFETY: both names are NUL-terminated.
    if unsafe { libc::removexattr(path.as_ptr(), name.as_ptr(), 0) } == 0 {
        return Ok(());
    }
    let err = io::Error::last_os_error();
    if err.raw_os_error() == Some(libc::ENOATTR) { Ok(()) } else { Err(err) }
}

/// The strings of a property list that is an array of strings; no data is
/// an empty list.
#[cfg(target_os = "macos")]
fn tag_list(plist: &[u8]) -> Option<Vec<String>> {
    use core_foundation::array::CFArray;
    use core_foundation::data::CFData;
    use core_foundation::propertylist::{CFPropertyList, create_with_data, kCFPropertyListImmutable};
    if plist.is_empty() {
        return Some(Vec::new());
    }
    let (list, _) = create_with_data(CFData::from_buffer(plist), kCFPropertyListImmutable).ok()?;
    // SAFETY: `create_with_data` returned a new, non-null property list.
    let list = unsafe { CFPropertyList::wrap_under_create_rule(list) };
    strings(&list.downcast_into::<CFArray>()?)
}

/// The items of `array`; none when one is not a string.
#[cfg(target_os = "macos")]
fn strings(array: &core_foundation::array::CFArray) -> Option<Vec<String>> {
    use core_foundation::base::{CFType, TCFType};
    use core_foundation::string::CFString;
    array
        .iter()
        // SAFETY: the array's items are valid Core Foundation objects it owns.
        .map(|item| unsafe { CFType::wrap_under_get_rule(*item) }.downcast::<CFString>().map(|s| s.to_string()))
        .collect()
}

#[cfg(target_os = "macos")]
fn write_tags(path: &Path, tags: &[String]) -> io::Result<()> {
    use core_foundation::array::CFArray;
    use core_foundation::base::TCFType;
    use core_foundation::propertylist::{create_data, kCFPropertyListBinaryFormat_v1_0};
    use core_foundation::string::CFString;
    if tags.is_empty() {
        return remove_attribute(path, TAGS);
    }
    let strings: Vec<CFString> = tags.iter().map(|t| CFString::new(t)).collect();
    let array = CFArray::from_CFTypes(&strings);
    let data = create_data(array.as_CFTypeRef(), kCFPropertyListBinaryFormat_v1_0)
        .map_err(|e| io::Error::other(e.description().to_string()))?;
    set_attribute(path, TAGS, data.bytes())
}

/// Sets the label (bits 1 to 3 of byte 9 of the Finder info) to the color
/// numbered `color`. Finder info left all zero is removed.
#[cfg(target_os = "macos")]
fn set_label(path: &Path, color: u8) -> io::Result<()> {
    let mut old = attribute(path, FINDER_INFO)?.unwrap_or_default();
    old.resize(32, 0);
    let mut info = old.clone();
    info[9] = (info[9] & !0x0e) | (color << 1);
    if info == old {
        Ok(())
    } else if info.iter().all(|&b| b == 0) {
        remove_attribute(path, FINDER_INFO)
    } else {
        set_attribute(path, FINDER_INFO, &info)
    }
}

#[cfg(target_os = "macos")]
mod native {
    use std::ffi::{c_char, c_void};

    use core_foundation::array::CFArray;
    use core_foundation::base::TCFType;

    #[link(name = "objc")]
    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> *mut c_void;
        fn sel_registerName(name: *const c_char) -> *const c_void;
        fn objc_msgSend();
        fn objc_autoreleasePoolPush() -> *mut c_void;
        fn objc_autoreleasePoolPop(pool: *mut c_void);
    }

    /// Finder's names of the label colors by color number, 0 for none:
    /// `[[NSWorkspace sharedWorkspace] fileLabels]`.
    pub fn file_labels() -> Option<Vec<String>> {
        // SAFETY: objc_msgSend is called through the exact type of both
        // messages (no argument, an id returned); a message to nil returns
        // nil. The NSArray of NSStrings is toll-free bridged to CFArray and
        // CFString, and read before its autorelease pool is drained.
        unsafe {
            let send: extern "C" fn(*const c_void, *const c_void) -> *const c_void =
                std::mem::transmute(objc_msgSend as *const ());
            let pool = objc_autoreleasePoolPush();
            let workspace = send(objc_getClass(c"NSWorkspace".as_ptr()), sel_registerName(c"sharedWorkspace".as_ptr()));
            let array = send(workspace, sel_registerName(c"fileLabels".as_ptr()));
            let labels =
                if array.is_null() { None } else { super::strings(&CFArray::wrap_under_get_rule(array.cast())) };
            objc_autoreleasePoolPop(pool);
            labels
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tag_s_color_is_the_number_after_its_name() {
        assert_eq!(TagColor::of_tag("Red\n6"), Some(("Red", TagColor::Red)));
        assert_eq!(TagColor::of_tag("Grey\n1"), Some(("Grey", TagColor::Gray)));
        assert_eq!(TagColor::of_tag("Work\n0"), None, "a tag without a color");
        assert_eq!(TagColor::of_tag("Work"), None);
        assert_eq!((name_of("Urgent\n6"), name_of("Work\n0"), name_of("Work")), ("Urgent", "Work", "Work"));
        let tags = ["Red\n6", "Work\n0", "Blue\n4", "Urgent\n6"].map(String::from);
        assert_eq!(colors(&tags), vec![TagColor::Red, TagColor::Blue], "each color once, in the folder's order");
    }

    #[test]
    fn a_color_s_own_tag_goes_on_or_off_by_its_name_alone() {
        let tags = ["Red\n6", "Work", "Urgent\n6", "Blue\n4"].map(String::from).to_vec();
        assert_eq!(with_tag(tags.clone(), TagColor::Red, "Red", false), ["Work", "Urgent\n6", "Blue\n4"]);
        assert_eq!(with_tag(tags.clone(), TagColor::Red, "Red", true), tags, "already on");
        assert_eq!(with_tag(tags.clone(), TagColor::Gray, "Grey", false), tags, "already off");
        assert_eq!(with_tag(tags, TagColor::Gray, "Grey", true), ["Red\n6", "Work", "Urgent\n6", "Blue\n4", "Grey\n1"]);
        assert_eq!(with_tag(Vec::new(), TagColor::Green, "Grün", true), ["Grün\n2"]);
    }

    #[test]
    fn the_label_is_the_color_of_the_last_colored_tag() {
        assert_eq!(label_of(&["Red\n6", "Blue\n4", "Work"].map(String::from)), TagColor::Blue as u8);
        assert_eq!(label_of(&["Red\n6", "Work\n0"].map(String::from)), TagColor::Red as u8);
        assert_eq!(label_of(&["Work".to_string()]), 0);
        assert_eq!(label_of(&[]), 0);
    }

    /// A folder tagged Red and Blue in Finder, as its attribute holds it.
    #[cfg(target_os = "macos")]
    const RED_BLUE: &[u8] = &[
        0x62, 0x70, 0x6c, 0x69, 0x73, 0x74, 0x30, 0x30, 0xa2, 0x01, 0x02, 0x55, 0x52, 0x65, 0x64, 0x0a, 0x36, 0x56,
        0x42, 0x6c, 0x75, 0x65, 0x0a, 0x34, 0x08, 0x0b, 0x11, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x01, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x18,
    ];

    #[cfg(target_os = "macos")]
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rosier-finder-tags-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn finder_names_every_label_color() {
        let labels = native::file_labels().expect("NSWorkspace gives the label names");
        assert!(labels.len() >= 8, "{labels:?}");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn folder_tags_are_read_from_finder_s_attribute() {
        assert_eq!(tag_list(RED_BLUE), Some(vec!["Red\n6".to_string(), "Blue\n4".to_string()]));
        assert_eq!(tag_list(b"not a property list"), None);
        assert_eq!(tag_list(b""), Some(Vec::new()), "an empty attribute");
        let dir = scratch("read");
        let (tagged, plain) = (dir.join("tagged"), dir.join("plain"));
        std::fs::create_dir_all(&tagged).unwrap();
        std::fs::create_dir_all(&plain).unwrap();
        set_attribute(&tagged, TAGS, RED_BLUE).unwrap();
        let found = of_folders(&[tagged.clone(), plain, dir.join("missing")]);
        assert_eq!(found.colors, HashMap::from([(tagged.clone(), vec![TagColor::Red, TagColor::Blue])]));
        assert_eq!(found.names, HashMap::from([(tagged, vec!["Red".to_string(), "Blue".to_string()])]));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn setting_a_tag_writes_the_attribute_finder_reads_and_keeps_what_it_cannot_read() {
        let dir = scratch("write");
        set_attribute(&dir, TAGS, RED_BLUE).unwrap();
        set_tag(&dir, TagColor::Gray, "Grey", true).unwrap();
        assert_eq!(stored_tags(&dir), ["Red\n6", "Blue\n4", "Grey\n1"]);
        for (color, name) in [(TagColor::Red, "Red"), (TagColor::Blue, "Blue"), (TagColor::Gray, "Grey")] {
            set_tag(&dir, color, name, false).unwrap();
        }
        assert_eq!(attribute(&dir, TAGS).unwrap(), None, "the last tag off takes the attribute away");
        set_attribute(&dir, TAGS, b"").unwrap();
        set_tag(&dir, TagColor::Red, "Red", true).unwrap();
        assert_eq!(stored_tags(&dir), ["Red\n6"], "an empty attribute is an empty list");
        set_attribute(&dir, TAGS, b"not a property list").unwrap();
        assert!(set_tag(&dir, TagColor::Red, "Red", true).is_err());
        assert_eq!(attribute(&dir, TAGS).unwrap().as_deref(), Some(&b"not a property list"[..]));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn the_folder_s_label_follows_its_last_colored_tag() {
        let dir = scratch("label");
        let mut info = [0u8; 32];
        info[9] = 0x0c;
        set_attribute(&dir, FINDER_INFO, &info).unwrap();
        set_tag(&dir, TagColor::Red, "Red", true).unwrap();
        set_tag(&dir, TagColor::Red, "Red", false).unwrap();
        assert_eq!(attribute(&dir, FINDER_INFO).unwrap(), None, "no label left, and nothing else in it");
        set_attribute(&dir, TAGS, RED_BLUE).unwrap();
        info[9] = 0x08;
        info[10] = 0x01;
        set_attribute(&dir, FINDER_INFO, &info).unwrap();
        set_tag(&dir, TagColor::Blue, "Blue", false).unwrap();
        info[9] = 0x0c;
        assert_eq!(attribute(&dir, FINDER_INFO).unwrap(), Some(info.to_vec()), "red, the rest as it was");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
