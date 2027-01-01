//! The password as it is kept and answered, and the picture of the lock screen.

use super::*;
use rosier_media::test_dir::TempDir;

#[test]
fn letters_digits_and_symbols_make_a_password() {
    for good in ["1234", "abcd", "!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~", "aB3!", &"x".repeat(64)] {
        assert!(valid(good), "{good}");
    }
    for bad in ["", "123", "ab cd", "パスワード", "ａｂｃｄ", "pass\n", "🦊🦊🦊🦊", &"x".repeat(65)] {
        assert!(!valid(bad), "{bad}");
        assert!(Password::new(bad).is_err(), "{bad}");
    }
}

#[test]
fn only_the_password_is_taken() {
    let p = Password::new("Rosier-1").unwrap();
    assert!(p.is("Rosier-1"));
    for other in ["rosier-1", "Rosier-", "Rosier-12", "", "Rosier-1 "] {
        assert!(!p.is(other), "{other}");
    }
}

#[test]
fn it_is_kept_without_the_password_in_it() {
    let dir = TempDir::new("lock-kept");
    let db = Home::at(dir.join("rosier.db"));
    assert_eq!(read(&db), None);
    let (p, again) = (Password::new("hunter22").unwrap(), Password::new("hunter22").unwrap());
    assert_ne!(p.hash, again.hash, "a salt of its own each time");
    write(&db, Some(&p)).unwrap();
    assert_eq!(read(&db).as_ref(), Some(&p));
    let text = std::fs::read_to_string(db.lock()).unwrap();
    assert!(!text.contains("hunter22"), "{text}");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        assert_eq!(std::fs::metadata(db.lock()).unwrap().permissions().mode() & 0o77, 0, "for this user alone");
    }
    write(&db, None).unwrap();
    assert_eq!(read(&db), None);
    write(&db, None).unwrap();
}

#[test]
fn a_broken_file_locks_nobody_out() {
    let dir = TempDir::new("lock-broken");
    let db = Home::at(dir.join("rosier.db"));
    let good = Password::new("1234").unwrap().to_text();
    for bad in ["", "argon2id", "argon2id 1 1 1 00 00", &good.replace("argon2id", "md5"), &good[..60], "\u{0}é"] {
        std::fs::write(db.lock(), bad).unwrap();
        assert_eq!(read(&db), None, "{bad}");
    }
    // The count alone lost costs nothing.
    std::fs::write(db.lock(), good.lines().next().unwrap()).unwrap();
    assert!(read(&db).unwrap().is("1234"));
}

#[test]
fn every_fifth_wrong_password_in_a_row_waits() {
    let mut p = Password::new("1234").unwrap();
    for _ in 0..4 {
        p.answered(false, 100);
        assert_eq!(p.wait(100), 0);
    }
    p.answered(false, 100);
    assert_eq!((p.wait(100), p.wait(101), p.wait(129), p.wait(130)), (30, 29, 1, 0));
    assert_eq!(p.wait(50), 30, "no longer than that with the clock set back");
    let mut back = Password::parse(&p.to_text()).unwrap();
    assert!(back.settle(50) && !back.settle(51));
    assert_eq!((back.wait(51), back.wait(80)), (29, 0), "and it goes on from there");
    let p2 = Password::parse(&p.to_text()).unwrap();
    assert_eq!(p2.wait(110), 20, "also after a start");
    p.answered(false, 200);
    assert_eq!(p.wait(200), 0, "then one at a time until the next fifth");
    p.answered(true, 201);
    assert_eq!((p.wrong, p.wait(201)), (0, 0));
}

/// A window that read the password before another one changed it neither
/// asks for the old one nor brings it back.
#[test]
fn the_answer_goes_by_the_password_kept_now() {
    let dir = TempDir::new("lock-answer");
    let db = Home::at(dir.join("rosier.db"));
    write(&db, Some(&Password::new("old-one").unwrap())).unwrap();
    write(&db, Some(&Password::new("new-one").unwrap())).unwrap();
    assert_eq!(answer(&db, "old-one", 100).1, Some(false));
    assert!(read(&db).unwrap().is("new-one"));
    assert_eq!(answer(&db, "new-one", 101).1, Some(true));
    assert_eq!(read(&db).unwrap().wrong, 0);
    for _ in 0..5 {
        assert_eq!(answer(&db, "x", 200).1, Some(false));
    }
    let (kept, waits) = answer(&db, "new-one", 201);
    assert_eq!((kept.unwrap().wait(201), waits), (29, None));
    write(&db, None).unwrap();
    assert_eq!(answer(&db, "x", 202), (None, Some(true)));
}

#[test]
fn the_picture_is_a_copy() {
    let dir = TempDir::new("lock-picture");
    let db = Home::at(dir.join("rosier.db"));
    let from = dir.join("mine.png");
    image::RgbImage::from_pixel(8, 4, image::Rgb([255, 0, 0])).save(&from).unwrap();
    assert!(own_picture(&db).is_none());
    keep_picture(&db, &picture_of(&from).unwrap(), &from).unwrap();
    assert!(origin_gone(&db).is_none());
    // Its folder gone with it, as with a drive taken out, says nothing.
    let away = dir.join("away");
    std::fs::create_dir(&away).unwrap();
    std::fs::rename(&from, away.join("mine.png")).unwrap();
    keep_picture(&db, &picture_of(&away.join("mine.png")).unwrap(), &away.join("mine.png")).unwrap();
    std::fs::rename(&away, dir.join("elsewhere")).unwrap();
    assert!(origin_gone(&db).is_none());
    std::fs::create_dir(&away).unwrap();
    assert!(origin_gone(&db).is_some(), "the folder is there and the picture is not");
    // On another drive now, the empty folder is where the picture's was mounted.
    let kept = std::fs::read(db.lock_picture_from()).unwrap();
    let path = kept.iter().position(|&b| b == b'\n').unwrap();
    std::fs::write(db.lock_picture_from(), [b"elsewhere", &kept[path..]].concat()).unwrap();
    assert!(origin_gone(&db).is_none());
    std::fs::write(away.join("another.png"), "x").unwrap();
    assert!(origin_gone(&db).is_some(), "not an empty one");
    #[cfg(target_os = "linux")]
    {
        let odd = dir.join(<std::ffi::OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(b"caf\xe9.png"));
        std::fs::copy(dir.join("elsewhere/mine.png"), &odd).unwrap();
        keep_picture(&db, &picture_of(&odd).unwrap(), &odd).unwrap();
        assert!(origin_gone(&db).is_none());
        std::fs::remove_file(&odd).unwrap();
        assert!(origin_gone(&db).is_some(), "under a name that is not UTF-8 too");
    }
    let kept = own_picture(&db).unwrap();
    assert_eq!((kept.width, kept.height), (8, 4));
    assert!(kept.pixels[2] > 200 && kept.pixels[0] < 60, "red, not blue");
    std::fs::write(dir.join("notes.txt"), "x").unwrap();
    std::fs::write(dir.join("bad.png"), "x").unwrap();
    for bad in ["notes.txt", "bad.png", "gone.png"] {
        assert!(picture_of(&dir.join(bad)).is_err(), "{bad}");
    }
    assert!(own_picture(&db).is_some(), "the one before stays");
    forget_picture(&db);
    assert!(own_picture(&db).is_none() && origin_gone(&db).is_none());
}

#[test]
fn every_background_that_comes_with_rosier_opens() {
    let dir = TempDir::new("lock-builtin");
    let db = Home::at(dir.join("rosier.db"));
    for b in Background::ALL {
        let picture = screen(&db, true, b).unwrap();
        assert_eq!((picture.width, picture.height), (2560, 1600), "{b:?}");
        assert_eq!(Background::from_key(b.key()), Some(b));
        let small = builtin_small(b).unwrap();
        assert_eq!((small.width, small.height), (240, 150), "{b:?}");
        // The same picture, by its middle.
        let middle = |p: &rosier_media::pixels::Bgra| {
            let k = ((p.height / 2 * p.width + p.width / 2) * 4) as usize;
            [p.pixels[k], p.pixels[k + 1], p.pixels[k + 2]]
        };
        let (a, z) = (middle(&small), middle(&picture));
        assert!(a.iter().zip(z).all(|(a, z)| a.abs_diff(z) < 60), "{b:?}: {a:?} and {z:?}");
    }
    // The one picked comes first.
    std::fs::write(dir.join("mine.png"), include_bytes!("../../assets/rosier-32.png")).unwrap();
    let mine = dir.join("mine.png");
    keep_picture(&db, &picture_of(&mine).unwrap(), &mine).unwrap();
    assert_eq!(screen(&db, true, Background::Paper).unwrap().width, 32);
    assert_eq!(screen(&db, false, Background::Paper).unwrap().width, 2560);
}

#[test]
fn a_password_that_cannot_be_read_now_is_still_known() {
    let dir = rosier_media::test_dir::TempDir::new("lock-unread");
    let db = Home::at(dir.join("rosier.db"));
    let known = Password::new("fox4321").unwrap();
    assert!(read_again(&db, Some(known.clone())).is_none(), "turned off elsewhere");
    // A folder in its place is there and cannot be read as a file.
    std::fs::create_dir(db.lock()).unwrap();
    assert!(read_again(&db, Some(known)).is_some());
}

/// The clock was set back while the password waits, and another window has set another one since.
#[test]
fn a_clock_set_back_brings_no_old_password_back() {
    let dir = TempDir::new("lock-clock");
    let db = Home::at(dir.join("rosier.db"));
    let (mut old, new) = (Password::new("1234").unwrap(), Password::new("5678").unwrap());
    (old.wrong, old.wrong_at) = (TRIES, 1000);
    write(&db, Some(&new)).unwrap();
    settle(&db, &mut old, 10);
    assert_eq!((read(&db), &old), (Some(new.clone()), &new));
    (old.wrong, old.wrong_at) = (TRIES, 1000);
    write(&db, None).unwrap();
    settle(&db, &mut old, 10);
    assert_eq!(read(&db), None);
}

/// A picture found gone goes only if it is still the one kept. Another rosier may have picked
/// a new one meanwhile, which stays. One that found it gone too lets go of its own after.
#[test]
fn a_picture_found_gone_takes_no_newer_one_along() {
    let dir = TempDir::new("lock-newer");
    let db = Home::at(dir.join("rosier.db"));
    let (old, new) = (dir.join("old.png"), dir.join("new.png"));
    for path in [&old, &new] {
        image::RgbImage::from_pixel(8, 4, image::Rgb([255, 0, 0])).save(path).unwrap();
    }
    keep_picture(&db, &picture_of(&old).unwrap(), &old).unwrap();
    std::fs::remove_file(&old).unwrap();
    let gone = origin_gone(&db).expect("the old one is gone");
    keep_picture(&db, &picture_of(&new).unwrap(), &new).unwrap();
    assert!(!forget_picture_from(&db, &gone));
    assert!(own_picture(&db).is_some() && origin_gone(&db).is_none());
    std::fs::remove_file(&new).unwrap();
    let gone = origin_gone(&db).unwrap();
    assert!(forget_picture_from(&db, &gone) && own_picture(&db).is_none());
    assert!(forget_picture_from(&db, &gone), "the other rosier's check");
}

/// While another rosier holds the lock of the picture, one is neither kept nor forgotten here.
#[test]
fn a_picture_waits_for_the_lock_another_rosier_holds() {
    let dir = TempDir::new("lock-held");
    let db = Home::at(dir.join("rosier.db"));
    let from = dir.join("mine.png");
    image::RgbImage::from_pixel(8, 4, image::Rgb([255, 0, 0])).save(&from).unwrap();
    keep_picture(&db, &picture_of(&from).unwrap(), &from).unwrap();
    std::fs::remove_file(&from).unwrap();
    let gone = origin_gone(&db).unwrap();
    let held = rosier_media::files::hold(&db.lock_picture_lock(), std::time::Duration::ZERO).unwrap();
    assert!(held.is_some());
    assert!(!forget_picture_from(&db, &gone) && own_picture(&db).is_some(), "not forgotten");
    let other = dir.join("other.png");
    image::RgbImage::from_pixel(8, 4, image::Rgb([0, 0, 255])).save(&other).unwrap();
    assert!(keep_picture(&db, &picture_of(&other).unwrap(), &other).is_err(), "not kept");
    drop(held);
    assert!(keep_picture(&db, &picture_of(&other).unwrap(), &other).is_ok());
}
