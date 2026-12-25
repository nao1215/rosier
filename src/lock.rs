//! The lock over the window: its password and how it is kept. Nothing here
//! draws.
//!
//! It keeps passers-by and family from the screen, not from the files, which
//! any other program opens. The password is still kept only as an Argon2 hash,
//! because people use one password in many places.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use argon2::{Algorithm, Argon2, Params, Version};

/// How long a password may be.
pub const MIN_LEN: usize = 4;
pub const MAX_LEN: usize = 64;

/// Wrong passwords in a row before the next one has to wait, and how long.
const TRIES: u32 = 5;
const WAIT_SECS: u64 = 30;

/// Whether `c` can be in a password: letters, digits and symbols of ASCII.
///
/// An input method shows the others while they are composed, and may give the
/// same word in another form the next time.
pub fn usable(c: char) -> bool {
    c.is_ascii_graphic()
}

/// Whether `password` can be set.
pub fn valid(password: &str) -> bool {
    password.chars().all(usable) && (MIN_LEN..=MAX_LEN).contains(&password.len())
}

/// The password as it is kept, and the wrong ones given for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Password {
    /// Memory (KiB), passes and lanes the hash was made with, so that a later
    /// version of rosier can use more.
    cost: [u32; 3],
    salt: [u8; 16],
    hash: [u8; 32],
    /// Wrong ones in a row, and when the last was given (Unix seconds). They
    /// are kept, or starting rosier again would start the count again.
    wrong: u32,
    wrong_at: u64,
}

impl Password {
    /// `password` under a salt of its own. It takes about 0.02 s.
    pub fn new(password: &str) -> Result<Self> {
        if !valid(password) {
            bail!("not a password that can be set");
        }
        let mut salt = [0; 16];
        getrandom::fill(&mut salt).context("no random numbers from the system")?;
        let cost = [Params::DEFAULT_M_COST, Params::DEFAULT_T_COST, Params::DEFAULT_P_COST];
        Ok(Self { cost, salt, hash: hash(password, &salt, cost)?, wrong: 0, wrong_at: 0 })
    }

    /// Whether `password` is the one. The answer takes the same time wherever
    /// the two differ.
    pub fn is(&self, password: &str) -> bool {
        let given = hash(password, &self.salt, self.cost).unwrap_or([0; 32]);
        given.iter().zip(&self.hash).fold(0, |all, (a, b)| all | (a ^ b)) == 0
    }

    /// Notes what `is` answered for a password given at `now`.
    pub fn answered(&mut self, right: bool, now: u64) {
        (self.wrong, self.wrong_at) = if right { (0, 0) } else { (self.wrong.saturating_add(1), now) };
    }

    /// Seconds from `now` until the next password is taken, 0 for at once.
    ///
    /// Every fifth wrong one in a row has it wait. A clock set back does not
    /// make that longer.
    pub fn wait(&self, now: u64) -> u64 {
        if self.wrong == 0 || !self.wrong.is_multiple_of(TRIES) {
            return 0;
        }
        WAIT_SECS.saturating_sub(now.saturating_sub(self.wrong_at))
    }

    fn to_text(&self) -> String {
        let [m, t, p] = self.cost;
        let (salt, hash) = (hex(&self.salt), hex(&self.hash));
        format!("argon2id {m} {t} {p} {salt} {hash}\nwrong {} {}\n", self.wrong, self.wrong_at)
    }

    fn parse(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        let mut words = lines.next()?.split(' ');
        if words.next()? != "argon2id" {
            return None;
        }
        let mut number = || words.next()?.parse().ok();
        let cost = [number()?, number()?, number()?];
        Params::new(cost[0], cost[1], cost[2], None).ok()?;
        let (salt, hash) = (from_hex(words.next()?)?, from_hex(words.next()?)?);
        let mut wrong = lines.next().unwrap_or_default().split(' ').skip(1);
        let count = wrong.next().and_then(|n| n.parse().ok()).unwrap_or(0);
        let at = wrong.next().and_then(|n| n.parse().ok()).unwrap_or(0);
        Some(Self { cost, salt, hash, wrong: count, wrong_at: at })
    }
}

fn hash(password: &str, salt: &[u8], [m, t, p]: [u32; 3]) -> Result<[u8; 32]> {
    let params = Params::new(m, t, p, None).map_err(|e| anyhow::anyhow!("{e}"))?;
    let mut out = [0; 32];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(password.as_bytes(), salt, &mut out)
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok(out)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn from_hex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let digits = text.as_bytes();
    if digits.len() != 2 * N || !digits.iter().all(u8::is_ascii_hexdigit) {
        return None;
    }
    let mut out = [0; N];
    for (o, two) in out.iter_mut().zip(digits.chunks(2)) {
        *o = u8::from_str_radix(std::str::from_utf8(two).ok()?, 16).ok()?;
    }
    Some(out)
}

/// Where the password is kept: beside the library database. Deleting the file
/// takes the password away and leaves everything else.
pub fn file(db_path: &Path) -> PathBuf {
    db_path.with_file_name("lock")
}

/// The password kept, or None without one.
///
/// A file that cannot be made sense of counts as none. Nobody could open such a
/// lock again.
pub fn read(db_path: &Path) -> Option<Password> {
    let text = std::fs::read_to_string(file(db_path)).ok()?;
    let password = Password::parse(&text);
    if password.is_none() {
        log::warn!("the lock file cannot be read, so there is no password");
    }
    password
}

/// Keeps `password`, or takes the one kept away.
pub fn write(db_path: &Path, password: Option<&Password>) -> Result<()> {
    let path = file(db_path);
    match password {
        Some(p) => crate::files::write_whole(&path, p.to_text().as_bytes(), true)?,
        None => match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        },
    }
    Ok(())
}

/// Looks whether `given` is the password, and keeps what it answered. None is
/// the answer when the next one has to wait.
///
/// It goes by the file, as another window of rosier may have changed the
/// password since this one read it. Without one any more, all is right.
pub fn answer(db_path: &Path, given: &str, now: u64) -> (Option<Password>, Option<bool>) {
    let Some(mut password) = read(db_path) else { return (None, Some(true)) };
    if password.wait(now) > 0 {
        return (Some(password), None);
    }
    let right = password.is(given);
    password.answered(right, now);
    if let Err(e) = write(db_path, Some(&password)) {
        log::warn!("keeping the count of wrong passwords: {e:#}");
    }
    (Some(password), Some(right))
}

/// The longest side of the picture kept for the lock screen, enough for most
/// screens.
const PICTURE_LONG: u32 = 2560;

/// The picture over the locked window, a copy of the one picked, so that
/// moving or deleting that one changes nothing.
pub fn picture_file(db_path: &Path) -> PathBuf {
    db_path.with_file_name("lockscreen.jpg")
}

/// The picture at `from` as `keep_picture` takes it.
pub fn picture_of(from: &Path) -> Result<Vec<u8>> {
    let entry = crate::media::entry(from.to_path_buf(), || from.metadata().ok())
        .filter(|e| e.kind == crate::media::Kind::Image)
        .context("not a picture")?;
    let picture = crate::thumb::decode_first(&entry, PICTURE_LONG)?.image;
    let rgb = picture.pixels.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0]]).collect();
    let rgb = image::RgbImage::from_raw(picture.width, picture.height, rgb).context("a picture cut short")?;
    let mut jpeg = Vec::new();
    rgb.write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 92))?;
    Ok(jpeg)
}

/// Keeps what `picture_of` made for the lock screen.
pub fn keep_picture(db_path: &Path, jpeg: &[u8]) -> Result<()> {
    crate::files::write_whole(&picture_file(db_path), jpeg, true)?;
    Ok(())
}

/// The picture kept, or None without one.
pub fn read_picture(db_path: &Path) -> Option<crate::pixels::Bgra> {
    let jpeg = std::fs::read(picture_file(db_path)).ok()?;
    let picture = image::load_from_memory_with_format(&jpeg, image::ImageFormat::Jpeg).ok()?.into_rgba8();
    Some(crate::pixels::Bgra::from_rgba(picture.width(), picture.height(), picture.into_raw()))
}

pub fn forget_picture(db_path: &Path) {
    let _ = std::fs::remove_file(picture_file(db_path));
}

/// The color of the lock screen without a picture.
pub const PLAIN: [u8; 3] = [0x11, 0x11, 0x13];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_dir::TempDir;

    #[test]
    fn letters_digits_and_symbols_make_a_password() {
        for good in ["1234", "abcd", "!\"#$%&'()*+,-./:;<=>?@[\\]^_`{|}~", "aB3!", &"x".repeat(64)] {
            assert!(valid(good), "{good}");
        }
        for bad in ["", "123", "ab cd", "パスワード", "ａｂｃｄ", "pass\n", "🦊🦊🦊🦊", &"x".repeat(65)]
        {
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
        let db = dir.join("rosier.db");
        assert_eq!(read(&db), None);
        let (p, again) = (Password::new("hunter22").unwrap(), Password::new("hunter22").unwrap());
        assert_ne!(p.hash, again.hash, "a salt of its own each time");
        write(&db, Some(&p)).unwrap();
        assert_eq!(read(&db).as_ref(), Some(&p));
        let text = std::fs::read_to_string(file(&db)).unwrap();
        assert!(!text.contains("hunter22"), "{text}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(std::fs::metadata(file(&db)).unwrap().permissions().mode() & 0o77, 0, "for this user alone");
        }
        write(&db, None).unwrap();
        assert_eq!(read(&db), None);
        write(&db, None).unwrap();
    }

    #[test]
    fn a_broken_file_locks_nobody_out() {
        let dir = TempDir::new("lock-broken");
        let db = dir.join("rosier.db");
        let good = Password::new("1234").unwrap().to_text();
        for bad in ["", "argon2id", "argon2id 1 1 1 00 00", &good.replace("argon2id", "md5"), &good[..60], "\u{0}é"] {
            std::fs::write(file(&db), bad).unwrap();
            assert_eq!(read(&db), None, "{bad}");
        }
        // The count alone lost costs nothing.
        std::fs::write(file(&db), good.lines().next().unwrap()).unwrap();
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
        let db = dir.join("rosier.db");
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
        let db = dir.join("rosier.db");
        let from = dir.join("mine.png");
        image::RgbImage::from_pixel(8, 4, image::Rgb([255, 0, 0])).save(&from).unwrap();
        assert!(read_picture(&db).is_none());
        keep_picture(&db, &picture_of(&from).unwrap()).unwrap();
        std::fs::remove_file(&from).unwrap();
        let kept = read_picture(&db).unwrap();
        assert_eq!((kept.width, kept.height), (8, 4));
        assert!(kept.pixels[2] > 200 && kept.pixels[0] < 60, "red, not blue");
        std::fs::write(dir.join("notes.txt"), "x").unwrap();
        std::fs::write(dir.join("bad.png"), "x").unwrap();
        for bad in ["notes.txt", "bad.png", "gone.png"] {
            assert!(picture_of(&dir.join(bad)).is_err(), "{bad}");
        }
        assert!(read_picture(&db).is_some(), "the one before stays");
        forget_picture(&db);
        assert!(read_picture(&db).is_none());
    }
}
