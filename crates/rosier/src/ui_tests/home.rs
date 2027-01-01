//! What rosier leaves in its data folder: only the files `Home::all` lists.

use super::*;
use crate::lock::Password;

/// Every file under `dir`.
fn files_under(dir: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() { found.extend(files_under(&path)) } else { found.push(path) }
    }
    found
}

#[gpui::test]
fn rosier_writes_only_what_its_home_says(cx: &mut TestAppContext) {
    let mut b = board::open(cx);
    b.put(&["trip/img_0.jpg"]);
    let mut h = b.h;
    let picture = h.read(|r| r.base.lib.sources()[0].path.join("trip/img_1.jpg"));
    h.update(|r, cx| {
        r.base.window.set_language(1, &r.base.home, cx);
        r.shell.lock.set_password(&r.base.home, Some(Password::new("1234").unwrap())).unwrap();
        crate::lock::keep_picture(&r.base.home, &crate::lock::picture_of(&picture).unwrap(), &picture).unwrap();
    });
    h.settle();
    let home = h.read(|r| r.base.home.clone());
    let dir = h.close();
    let real = |p: &Path| p.canonicalize().unwrap_or_else(|_| p.to_path_buf());
    let known: Vec<PathBuf> = home.all().iter().map(|p| real(p)).collect();
    let found = files_under(&dir.0.join("data"));
    assert!(found.iter().any(|f| f.ends_with("lockscreen.jpg")), "the test wrote the lock screen picture: {found:?}");
    for file in found {
        let file = real(&file);
        assert!(known.iter().any(|k| file == *k || file.starts_with(k)), "{} is not in Home::all", file.display());
    }
}
