//! The lock over the window: its password and how it is kept. Nothing here
//! draws.
//!
//! It keeps passers-by and family from the screen, not from the files, which
//! any other program opens. The password is still kept only as an Argon2 hash,
//! because people use one password in many places.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use argon2::{Algorithm, Argon2, Params, Version};

use crate::prefs::Background;
use rosier_media::pixels::Bgra;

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
    fn answered(&mut self, right: bool, now: u64) {
        (self.wrong, self.wrong_at) = if right { (0, 0) } else { (self.wrong.saturating_add(1), now) };
    }

    /// The clock is at `now`. Set back, it is as if the last wrong password came now, or the wait
    /// would last until the clock is there again. Returns whether that changed something.
    pub fn settle(&mut self, now: u64) -> bool {
        let ahead = self.wrong_at > now;
        self.wrong_at = self.wrong_at.min(now);
        ahead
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
    let byte = |two| u8::from_str_radix(std::str::from_utf8(two).ok()?, 16).ok();
    digits.chunks(2).map(byte).collect::<Option<Vec<_>>>()?.try_into().ok()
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

/// The password kept, as another window of rosier may have set one or turned it
/// off. `known` when its file is there but cannot be read just now.
pub fn read_again(db_path: &Path, known: Option<Password>) -> Option<Password> {
    match std::fs::read(file(db_path)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => known,
        _ => read(db_path),
    }
}

/// Keeps `password`, or takes the one kept away.
pub fn write(db_path: &Path, password: Option<&Password>) -> Result<()> {
    let path = file(db_path);
    match password {
        Some(p) => rosier_media::files::write_whole(&path, p.to_text().as_bytes(), true)?,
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
    let moved = password.settle(now);
    if password.wait(now) > 0 {
        if moved {
            keep(db_path, &password);
        }
        return (Some(password), None);
    }
    let right = password.is(given);
    password.answered(right, now);
    keep(db_path, &password);
    (Some(password), Some(right))
}

/// Keeps how many wrong ones were given, and when.
fn keep(db_path: &Path, password: &Password) {
    if let Err(e) = write(db_path, Some(password)) {
        log::warn!("keeping the count of wrong passwords: {e:#}");
    }
}

/// `settle` for a password that waits, kept for the next `answer`. Like that, it goes
/// by the file.
pub fn settle(db_path: &Path, password: &mut Password, now: u64) {
    if password.settle(now)
        && let Some(mut there) = read(db_path)
    {
        if there.settle(now) {
            keep(db_path, &there);
        }
        *password = there;
    }
}

/// The longest side of the picture kept for the lock screen, enough for most
/// screens.
const PICTURE_LONG: u32 = 2560;

/// The user's picture for the locked window, a copy of the one picked.
pub fn picture_file(db_path: &Path) -> PathBuf {
    db_path.with_file_name("lockscreen.jpg")
}

/// Where the path of the one picked is kept.
fn origin_file(db_path: &Path) -> PathBuf {
    db_path.with_file_name("lockscreen.from")
}

/// Where the picture picked was, if it was deleted since, so that its copy goes too
/// (see `forget_picture_from`).
///
/// A drive that is not there now takes its folders along, or leaves the empty
/// folder it was mounted on. That says nothing about the picture.
pub fn origin_gone(db_path: &Path) -> Option<Vec<u8>> {
    let kept = std::fs::read(origin_file(db_path)).ok()?;
    let (device, from) = kept.iter().position(|&b| b == b'\n').map(|n| (&kept[..n], &kept[n + 1..]))?;
    let from = path_of(from)?;
    let folder = from.parent().filter(|f| f.is_dir())?;
    let empty = std::fs::read_dir(folder).is_ok_and(|mut files| files.next().is_none());
    let same_drive = device == device_of(&from).as_bytes();
    (matches!(from.try_exists(), Ok(false)) && (same_drive || !empty)).then_some(kept)
}

/// Forgets the picture kept if it is still the one made from `origin`, as `origin_gone` said.
/// Another rosier may have picked another since. Returns whether it was.
pub fn forget_picture_from(db_path: &Path, origin: &[u8]) -> bool {
    // Held by another rosier all the while, it may be picking a new one, and this one stays.
    let Ok(_held) = hold(db_path) else { return false };
    match std::fs::read(origin_file(db_path)) {
        Ok(now) if now == origin => {
            remove_picture(db_path);
            true
        }
        // Another rosier found it gone first, and the picture went with it.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => !picture_file(db_path).exists(),
        _ => false,
    }
}

/// Holds the lock of the lock screen's picture, so that one rosier keeps or forgets it while
/// another checks it. Without it, as on a file system with no locks, all goes on.
fn hold(db_path: &Path) -> std::io::Result<Option<std::fs::File>> {
    rosier_media::files::hold(&db_path.with_file_name("lockscreen.lock"), std::time::Duration::from_secs(2))
}

/// The drive the folder of `from` is on, as it is kept.
fn device_of(from: &Path) -> String {
    from.parent().and_then(rosier_media::files::device).map_or_else(String::new, |d| d.to_string())
}

#[cfg(unix)]
fn path_of(kept: &[u8]) -> Option<PathBuf> {
    Some(PathBuf::from(<std::ffi::OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(kept)))
}

#[cfg(not(unix))]
fn path_of(kept: &[u8]) -> Option<PathBuf> {
    Some(PathBuf::from(std::str::from_utf8(kept).ok()?))
}

/// The picture at `from` as `keep_picture` takes it.
pub fn picture_of(from: &Path) -> Result<Vec<u8>> {
    let picture = small(from, PICTURE_LONG)?;
    let rgb = picture.pixels.as_chunks::<4>().0.iter().flat_map(|p| [p[2], p[1], p[0]]).collect();
    let rgb = image::RgbImage::from_raw(picture.width, picture.height, rgb).context("a picture cut short")?;
    let mut jpeg = Vec::new();
    rgb.write_with_encoder(image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 92))?;
    Ok(jpeg)
}

/// The picture at `from`, no longer than `long` on a side.
pub fn small(from: &Path, long: u32) -> Result<Bgra> {
    let entry = rosier_media::media::entry(from.to_path_buf(), || from.metadata().ok())
        .filter(|e| e.kind == rosier_media::media::Kind::Image)
        .context("not a picture")?;
    Ok(rosier_media::picture::decode_first(&entry, long)?.image)
}

/// Keeps what `picture_of` made of `from` for the lock screen.
pub fn keep_picture(db_path: &Path, jpeg: &[u8], from: &Path) -> Result<()> {
    // Not while another rosier checks the one before, which could delete this one.
    let _held = hold(db_path).context("another Rosier window is changing the lock screen picture")?;
    rosier_media::files::write_whole(&picture_file(db_path), jpeg, true)?;
    // UTF-8 on Windows, and the bytes the system has elsewhere.
    let kept = [device_of(from).as_bytes(), b"\n", from.as_os_str().as_encoded_bytes()].concat();
    rosier_media::files::write_whole(&origin_file(db_path), &kept, true)?;
    Ok(())
}

/// What the lock screen shows, the picture kept if `own` or else `background`.
pub fn screen(db_path: &Path, own: bool, background: Background) -> Option<Bgra> {
    own.then(|| own_picture(db_path)).flatten().or_else(|| builtin(background))
}

/// The picture kept, or None without one.
fn own_picture(db_path: &Path) -> Option<Bgra> {
    decoded(&std::fs::read(picture_file(db_path)).ok()?, image::ImageFormat::Jpeg)
}

/// One of the pictures that come with rosier. They were drawn for it by a
/// program, with nothing in them from elsewhere.
fn builtin(background: Background) -> Option<Bgra> {
    let webp: &[u8] = match background {
        Background::Paper => include_bytes!("../assets/lock/paper.webp"),
        Background::Crystal => include_bytes!("../assets/lock/crystal.webp"),
        Background::Dunes => include_bytes!("../assets/lock/dunes.webp"),
        Background::Mist => include_bytes!("../assets/lock/mist.webp"),
        Background::Aurora => include_bytes!("../assets/lock/aurora.webp"),
    };
    decoded(webp, image::ImageFormat::WebP)
}

/// `builtin`, 240 pixels wide, to pick it by.
pub fn builtin_small(background: Background) -> Option<Bgra> {
    let webp: &[u8] = match background {
        Background::Paper => include_bytes!("../assets/lock/small/paper.webp"),
        Background::Crystal => include_bytes!("../assets/lock/small/crystal.webp"),
        Background::Dunes => include_bytes!("../assets/lock/small/dunes.webp"),
        Background::Mist => include_bytes!("../assets/lock/small/mist.webp"),
        Background::Aurora => include_bytes!("../assets/lock/small/aurora.webp"),
    };
    decoded(webp, image::ImageFormat::WebP)
}

fn decoded(file: &[u8], format: image::ImageFormat) -> Option<Bgra> {
    let picture = image::load_from_memory_with_format(file, format).ok()?.into_rgba8();
    Some(Bgra::from_rgba(picture.width(), picture.height(), picture.into_raw()))
}

pub fn forget_picture(db_path: &Path) {
    let _held = hold(db_path).ok().flatten();
    remove_picture(db_path);
}

fn remove_picture(db_path: &Path) {
    let _ = std::fs::remove_file(picture_file(db_path));
    let _ = std::fs::remove_file(origin_file(db_path));
}

#[cfg(test)]
mod tests;
