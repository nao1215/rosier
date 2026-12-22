//! Folder colors on macOS: the folder's Finder tags. Finder keeps them in
//! an extended attribute, a property list of strings, and the folder's
//! label in its Finder info. A folder labeled before macOS had tags has
//! only the label, which macOS reads as the tag of that color.

use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use core_foundation::array::CFArray;
use core_foundation::base::{CFType, TCFType};
use core_foundation::string::CFString;

use super::{Change, Color, tag_list};

const TAGS: &CStr = c"com.apple.metadata:_kMDItemUserTags";
const FINDER_INFO: &CStr = c"com.apple.FinderInfo";

/// The colors of the tags of each of `folders` whose tags can be read.
pub fn read(folders: &[PathBuf]) -> HashMap<PathBuf, Vec<Color>> {
    let colors_of = |folder: &PathBuf| {
        let colors = match attribute(folder, TAGS).ok()? {
            Some(data) => tag_list::colors(&tag_list(&data)?),
            None => Color::numbered(label(folder).ok()?.into()).into_iter().collect(),
        };
        Some((folder.clone(), colors))
    };
    folders.iter().filter_map(colors_of).collect()
}

/// The names of the tags macOS has for the colors, in the system's
/// language, by color number. Call it on the main thread.
pub fn tag_names() -> Vec<String> {
    let english = ["", "Gray", "Green", "Purple", "Blue", "Yellow", "Red", "Orange"];
    file_labels().filter(|labels| labels.len() >= english.len()).unwrap_or_else(|| english.map(String::from).to_vec())
}

/// Makes `change` to the tags of the folder `dir`, with `names` from
/// `tag_names`, and sets the folder's label to match. A tag list rosier
/// cannot read is left as it is.
pub fn change(dir: &Path, change: Change, names: &[String]) -> io::Result<()> {
    change_with(dir, change, names, set_label)
}

/// `change`, with what sets the label given.
fn change_with(
    dir: &Path,
    change: Change,
    names: &[String],
    set_label: impl Fn(&Path, u8) -> io::Result<()>,
) -> io::Result<()> {
    // One change at a time: each reads the folder's tags before it writes.
    static CHANGING: Mutex<()> = Mutex::new(());
    let _changing = CHANGING.lock().unwrap_or_else(PoisonError::into_inner);
    let original = attribute(dir, TAGS)?;
    let tags = match &original {
        Some(data) => tag_list(data).ok_or_else(|| io::Error::other("its Finder tags are not a list of names"))?,
        None => match label(dir)? {
            0 => Vec::new(),
            label => vec![format!("{}\n{label}", names[usize::from(label)])],
        },
    };
    let new = tag_list::changed(tags.clone(), change, |color| names[color as usize].clone());
    let wrote = new != tags;
    if wrote {
        write_tags(dir, &new)?;
    }
    if let Err(e) = set_label(dir, tag_list::label_of(&new)) {
        // The tags go back as they were, so a save that failed halfway
        // leaves the folder's colors as they were before it.
        if wrote {
            let undone = match &original {
                Some(data) => set_attribute(dir, TAGS, data),
                None => remove_attribute(dir, TAGS),
            };
            if let Err(undo) = undone {
                log::warn!("could not put back the Finder tags of {}: {undo}", dir.display());
            }
        }
        return Err(e);
    }
    Ok(())
}

fn c_path(path: &Path) -> io::Result<CString> {
    use std::os::unix::ffi::OsStrExt;
    CString::new(path.as_os_str().as_bytes()).map_err(io::Error::other)
}

/// The bytes of the attribute `name`; none when the file has no such
/// attribute.
fn attribute(path: &Path, name: &CStr) -> io::Result<Option<Vec<u8>>> {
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

fn set_attribute(path: &Path, name: &CStr, data: &[u8]) -> io::Result<()> {
    let path = c_path(path)?;
    // SAFETY: NUL-terminated names and a buffer of the given length.
    if unsafe { libc::setxattr(path.as_ptr(), name.as_ptr(), data.as_ptr().cast(), data.len(), 0, 0) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

/// Removes the attribute `name`; one already gone is fine.
fn remove_attribute(path: &Path, name: &CStr) -> io::Result<()> {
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
fn tag_list(plist: &[u8]) -> Option<Vec<String>> {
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
fn strings(array: &CFArray) -> Option<Vec<String>> {
    array
        .iter()
        // SAFETY: the array's items are valid Core Foundation objects it owns.
        .map(|item| unsafe { CFType::wrap_under_get_rule(*item) }.downcast::<CFString>().map(|s| s.to_string()))
        .collect()
}

fn write_tags(path: &Path, tags: &[String]) -> io::Result<()> {
    use core_foundation::propertylist::{create_data, kCFPropertyListBinaryFormat_v1_0};
    if tags.is_empty() {
        return remove_attribute(path, TAGS);
    }
    let strings: Vec<CFString> = tags.iter().map(|t| CFString::new(t)).collect();
    let array = CFArray::from_CFTypes(&strings);
    let data = create_data(array.as_CFTypeRef(), kCFPropertyListBinaryFormat_v1_0)
        .map_err(|e| io::Error::other(e.description().to_string()))?;
    set_attribute(path, TAGS, data.bytes())
}

/// The label in the folder's Finder info: a color number, 0 for none.
fn label(path: &Path) -> io::Result<u8> {
    Ok(tag_list::label_in(&attribute(path, FINDER_INFO)?.unwrap_or_default()))
}

/// Sets the label in the folder's Finder info. Finder info left all zero
/// is removed.
fn set_label(path: &Path, label: u8) -> io::Result<()> {
    let old = attribute(path, FINDER_INFO)?.unwrap_or_default();
    let info = tag_list::with_label(old.clone(), label);
    let empty = info.iter().all(|&b| b == 0);
    if info == old || (old.is_empty() && empty) {
        Ok(())
    } else if empty {
        remove_attribute(path, FINDER_INFO)
    } else {
        set_attribute(path, FINDER_INFO, &info)
    }
}

/// Finder's names of the label colors by color number, 0 for none:
/// `[[NSWorkspace sharedWorkspace] fileLabels]`.
fn file_labels() -> Option<Vec<String>> {
    use std::ffi::{c_char, c_void};

    #[link(name = "objc")]
    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> *mut c_void;
        fn sel_registerName(name: *const c_char) -> *const c_void;
        fn objc_msgSend();
        fn objc_autoreleasePoolPush() -> *mut c_void;
        fn objc_autoreleasePoolPop(pool: *mut c_void);
    }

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
        let labels = if array.is_null() { None } else { strings(&CFArray::wrap_under_get_rule(array.cast())) };
        objc_autoreleasePoolPop(pool);
        labels
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder tagged Red and Blue in Finder, as its attribute holds it.
    const RED_BLUE: &[u8] = &[
        0x62, 0x70, 0x6c, 0x69, 0x73, 0x74, 0x30, 0x30, 0xa2, 0x01, 0x02, 0x55, 0x52, 0x65, 0x64, 0x0a, 0x36, 0x56,
        0x42, 0x6c, 0x75, 0x65, 0x0a, 0x34, 0x08, 0x0b, 0x11, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x01, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x00, 0x00, 0x18,
    ];

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rosier-folder-colors-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn stored_tags(dir: &Path) -> Vec<String> {
        attribute(dir, TAGS).unwrap().map(|data| tag_list(&data).unwrap()).unwrap_or_default()
    }

    fn english() -> Vec<String> {
        ["", "Gray", "Green", "Purple", "Blue", "Yellow", "Red", "Orange"].map(String::from).to_vec()
    }

    /// What macOS itself says of a folder: the names of its tags and its
    /// label number.
    mod system {
        use std::path::Path;

        use core_foundation::array::CFArray;
        use core_foundation::base::{CFType, CFTypeRef, TCFType};
        use core_foundation::number::CFNumber;
        use core_foundation::string::{CFString, CFStringRef};
        use core_foundation::url::{CFURL, CFURLRef, CFURLSetResourcePropertyForKey, kCFURLLabelNumberKey};

        #[link(name = "CoreFoundation", kind = "framework")]
        unsafe extern "C" {
            static kCFURLTagNamesKey: CFStringRef;
            fn CFURLCopyResourcePropertyForKey(
                url: CFURLRef,
                key: CFStringRef,
                value: *mut CFTypeRef,
                error: *mut std::ffi::c_void,
            ) -> u8;
        }

        fn property(dir: &Path, key: CFStringRef) -> Option<CFType> {
            // A new URL each time: a URL keeps the values it has read.
            let url = CFURL::from_path(dir, true).unwrap();
            let mut value: CFTypeRef = std::ptr::null();
            // SAFETY: a valid URL and key; `value` receives an object the
            // caller owns, or stays null when the folder has no such value.
            unsafe {
                let read =
                    CFURLCopyResourcePropertyForKey(url.as_concrete_TypeRef(), key, &mut value, std::ptr::null_mut());
                assert_ne!(read, 0, "macOS could not read the folder's values");
                (!value.is_null()).then(|| CFType::wrap_under_create_rule(value))
            }
        }

        pub fn tag_names(dir: &Path) -> Vec<String> {
            // SAFETY: the key is a constant of Core Foundation.
            let names = property(dir, unsafe { kCFURLTagNamesKey });
            names.map_or_else(Vec::new, |names| super::strings(&names.downcast_into::<CFArray>().unwrap()).unwrap())
        }

        pub fn label(dir: &Path) -> i64 {
            // SAFETY: the key is a constant of Core Foundation.
            let label = property(dir, unsafe { kCFURLLabelNumberKey });
            label.map_or(0, |label| label.downcast_into::<CFNumber>().unwrap().to_i64().unwrap())
        }

        /// Tags the folder as Finder does.
        pub fn set_tag_names(dir: &Path, names: &[&str]) {
            let url = CFURL::from_path(dir, true).unwrap();
            let names: Vec<CFString> = names.iter().map(|n| CFString::new(n)).collect();
            let names = CFArray::from_CFTypes(&names);
            // SAFETY: a valid URL, key and value; no error is asked for.
            let set = unsafe {
                CFURLSetResourcePropertyForKey(
                    url.as_concrete_TypeRef(),
                    kCFURLTagNamesKey,
                    names.as_CFTypeRef(),
                    std::ptr::null_mut(),
                )
            };
            assert_ne!(set, 0, "macOS could not tag the folder");
        }
    }

    #[test]
    fn macos_names_every_tag_color() {
        let names = tag_names();
        assert_eq!(names.len(), 8, "{names:?}");
        assert!(names[1..].iter().all(|name| !name.is_empty()), "{names:?}");
    }

    #[test]
    fn colors_are_read_from_the_attribute_finder_writes() {
        assert_eq!(tag_list(RED_BLUE), Some(vec!["Red\n6".to_string(), "Blue\n4".to_string()]));
        assert_eq!(tag_list(b"not a property list"), None);
        assert_eq!(tag_list(b""), Some(Vec::new()), "an empty attribute");
        let dir = scratch("read");
        let (tagged, plain, no_color) = (dir.join("tagged"), dir.join("plain"), dir.join("no color"));
        for folder in [&tagged, &plain, &no_color] {
            std::fs::create_dir_all(folder).unwrap();
        }
        set_attribute(&tagged, TAGS, RED_BLUE).unwrap();
        write_tags(&no_color, &["Work".to_string()]).unwrap();
        let found = read(&[tagged.clone(), plain.clone(), no_color.clone(), dir.join("missing")]);
        let read_ones = HashMap::from([(tagged, vec![Color::Red, Color::Blue]), (plain, vec![]), (no_color, vec![])]);
        assert_eq!(found, read_ones, "not the folder that cannot be read");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// What rosier writes is what macOS reads, and what macOS writes is
    /// what rosier reads.
    #[test]
    fn macos_reads_the_colors_rosier_sets() {
        let dir = scratch("system");
        let names = tag_names();
        let name = |color: Color| names[color as usize].as_str();
        let colors = |dir: &Path| read(&[dir.to_path_buf()]).remove(dir).unwrap_or_default();

        system::set_tag_names(&dir, &[name(Color::Red), "Work"]);
        assert_eq!(colors(&dir), [Color::Red], "macOS tagged it red");

        change(&dir, Change::Put(Color::Blue), &names).unwrap();
        assert_eq!(system::tag_names(&dir), [name(Color::Red), "Work", name(Color::Blue)]);
        assert_eq!(system::label(&dir), Color::Blue as i64);

        change(&dir, Change::Take(Color::Blue), &names).unwrap();
        assert_eq!(system::tag_names(&dir), [name(Color::Red), "Work"]);
        assert_eq!(system::label(&dir), Color::Red as i64);

        // A tag of the user's own that is red too.
        write_tags(&dir, &[format!("{}\n6", name(Color::Red)), "Work".to_string(), "Urgent\n6".to_string()]).unwrap();
        change(&dir, Change::Take(Color::Red), &names).unwrap();
        assert_eq!(system::tag_names(&dir), ["Work"], "every red tag went");
        assert_eq!(system::label(&dir), 0);

        change(&dir, Change::Put(Color::Green), &names).unwrap();
        change(&dir, Change::Put(Color::Orange), &names).unwrap();
        change(&dir, Change::TakeAll, &names).unwrap();
        assert_eq!(system::tag_names(&dir), ["Work"], "the tag without a color stays");
        assert_eq!(system::label(&dir), 0);
        assert!(colors(&dir).is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A folder labeled before macOS had tags: it has the label's color,
    /// and keeps it when another color is put on.
    #[test]
    fn a_label_without_tags_is_the_tag_of_its_color() {
        let dir = scratch("label-only");
        let names = tag_names();
        let name = |color: Color| names[color as usize].as_str();
        set_label(&dir, Color::Green as u8).unwrap();
        assert_eq!(system::tag_names(&dir), [name(Color::Green)], "as macOS reads it");
        assert_eq!(read(std::slice::from_ref(&dir)), HashMap::from([(dir.clone(), vec![Color::Green])]));

        change(&dir, Change::Put(Color::Green), &names).unwrap();
        assert_eq!(attribute(&dir, TAGS).unwrap(), None, "already green: nothing is written");
        change(&dir, Change::Put(Color::Red), &names).unwrap();
        assert_eq!(system::tag_names(&dir), [name(Color::Green), name(Color::Red)]);
        assert_eq!(read(std::slice::from_ref(&dir))[&dir], [Color::Green, Color::Red]);

        change(&dir, Change::TakeAll, &names).unwrap();
        set_label(&dir, Color::Green as u8).unwrap();
        change(&dir, Change::Take(Color::Green), &names).unwrap();
        assert!(system::tag_names(&dir).is_empty());
        assert_eq!(system::label(&dir), 0);
        assert_eq!(read(std::slice::from_ref(&dir)), HashMap::from([(dir.clone(), vec![])]));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_change_keeps_a_tag_list_it_cannot_read() {
        let dir = scratch("write");
        set_attribute(&dir, TAGS, RED_BLUE).unwrap();
        change(&dir, Change::Put(Color::Gray), &english()).unwrap();
        assert_eq!(stored_tags(&dir), ["Red\n6", "Blue\n4", "Gray\n1"]);
        change(&dir, Change::TakeAll, &english()).unwrap();
        assert_eq!(attribute(&dir, TAGS).unwrap(), None, "the last tag off takes the attribute away");
        set_attribute(&dir, TAGS, b"").unwrap();
        change(&dir, Change::Put(Color::Red), &english()).unwrap();
        assert_eq!(stored_tags(&dir), ["Red\n6"], "an empty attribute is an empty list");
        set_attribute(&dir, TAGS, b"not a property list").unwrap();
        assert!(change(&dir, Change::Put(Color::Red), &english()).is_err());
        assert_eq!(attribute(&dir, TAGS).unwrap().as_deref(), Some(&b"not a property list"[..]));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_folder_that_cannot_be_written_keeps_its_colors() {
        use std::os::unix::fs::PermissionsExt;
        let dir = scratch("read-only");
        set_attribute(&dir, TAGS, RED_BLUE).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
        assert!(change(&dir, Change::Take(Color::Red), &english()).is_err());
        assert!(change(&dir, Change::Put(Color::Green), &english()).is_err());
        assert_eq!(stored_tags(&dir), ["Red\n6", "Blue\n4"]);
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The tags are written and the label is not: the tags go back, byte for
    /// byte, or away where there were none.
    #[test]
    fn tags_go_back_when_the_label_cannot_be_set() {
        let dir = scratch("undo");
        let full = |_: &Path, _: u8| Err(io::Error::other("disk full"));
        assert!(change_with(&dir, Change::Put(Color::Green), &english(), full).is_err());
        assert_eq!(attribute(&dir, TAGS).unwrap(), None);
        set_attribute(&dir, TAGS, RED_BLUE).unwrap();
        assert!(change_with(&dir, Change::Put(Color::Green), &english(), full).is_err());
        assert_eq!(attribute(&dir, TAGS).unwrap().as_deref(), Some(RED_BLUE));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_folder_s_label_follows_its_last_colored_tag() {
        let dir = scratch("label");
        let mut info = [0u8; 32];
        info[9] = 0x0c;
        set_attribute(&dir, FINDER_INFO, &info).unwrap();
        change(&dir, Change::Put(Color::Red), &english()).unwrap();
        change(&dir, Change::Take(Color::Red), &english()).unwrap();
        assert_eq!(attribute(&dir, FINDER_INFO).unwrap(), None, "no label left, and nothing else in it");
        set_attribute(&dir, TAGS, RED_BLUE).unwrap();
        info[9] = 0x08;
        info[10] = 0x01;
        set_attribute(&dir, FINDER_INFO, &info).unwrap();
        change(&dir, Change::Take(Color::Blue), &english()).unwrap();
        info[9] = 0x0c;
        assert_eq!(attribute(&dir, FINDER_INFO).unwrap(), Some(info.to_vec()), "red, the rest as it was");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
