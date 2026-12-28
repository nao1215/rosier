//! Headless library commands. SQL stays in `db`. Output and exit codes live
//! here.

use std::ffi::OsString;
use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::db;

pub const COMMANDS: &[&str] = &["add", "remove", "list", "scan", "info", "install-desktop"];
pub const USAGE: &str = "\
Usage:
  rosier [PATH...]                   open the viewer
  rosier add PATH...                 add folders to the library (no scan)
  rosier remove [--dry-run] PATH...  take folders out of the library (files stay)
  rosier list [--json]               folders in the library, with file counts
  rosier scan [--json] [PATH...]     update the index of all or the given folders
  rosier info [--json]               version, paths, counts and libmpv, for bug reports
  rosier install-desktop             add rosier to the app menu (Linux) or Start menu and Open with (Windows)
  rosier --help | --version

A folder named like a command opens as ./add. add, remove and scan need rosier
closed (exit code 4). ROSIER_DB picks another database. Run rosier COMMAND --help
for details.";

#[derive(Debug, PartialEq, Eq)]
pub struct Command {
    pub name: String,
    pub paths: Vec<PathBuf>,
    pub json: bool,
    pub dry_run: bool,
}

#[derive(Debug)]
struct Failure {
    code: u8,
    message: String,
}
impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}
impl std::error::Error for Failure {}
fn failure(code: u8, message: impl Into<String>) -> anyhow::Error {
    Failure { code, message: message.into() }.into()
}
pub fn argument(message: impl Into<String>) -> anyhow::Error {
    failure(2, message)
}

pub fn exit_code(error: &anyhow::Error) -> u8 {
    for cause in error.chain() {
        if let Some(e) = cause.downcast_ref::<Failure>() {
            return e.code;
        }
        if let Some(rusqlite::Error::SqliteFailure(e, _)) = cause.downcast_ref::<rusqlite::Error>()
            && matches!(e.code, rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked)
        {
            return 4;
        }
    }
    1
}

pub fn parse(name: &str, args: &[OsString]) -> Result<Command> {
    let mut command = Command { name: name.into(), paths: vec![], json: false, dry_run: false };
    let mut literal = false;
    for arg in args {
        match arg.to_str() {
            Some("--") if !literal => literal = true,
            Some("--json") if !literal && matches!(name, "list" | "scan" | "info") => command.json = true,
            Some("--dry-run") if !literal && name == "remove" => command.dry_run = true,
            _ if !literal && arg.as_encoded_bytes().starts_with(b"-") => {
                return Err(argument(format!("unknown option: {}", escape(&arg.to_string_lossy(), false))));
            }
            _ => command.paths.push(arg.into()),
        }
    }
    if matches!(name, "add" | "remove") && command.paths.is_empty() {
        return Err(argument(format!("{name} requires PATH")));
    }
    if matches!(name, "list" | "info" | "install-desktop") && !command.paths.is_empty() {
        return Err(argument(format!("{name} does not accept paths")));
    }
    Ok(command)
}

pub fn help(name: Option<&str>) -> String {
    let detail = match name {
        Some("add") => {
            "Usage: rosier add PATH...\n\nAdds existing folders to the library without scanning them (run rosier scan,\nor open rosier). A folder already inside the library changes nothing; adding\na parent folder takes in the folders under it, keeping their stars and favorites.\n"
        }
        Some("remove") => {
            "Usage: rosier remove [--dry-run] PATH...\n\nTakes folders out of the library, as added (also when the disk is not there).\nFiles are never touched, but the folder's stars, favorites, files hidden one by\none and playback history are forgotten; --dry-run only shows how many.\n"
        }
        Some("scan") => {
            "Usage: rosier scan [--json] [PATH...]\n\nUpdates the index of every folder, or of the folders given as added: new,\nchanged and newly missing files. Files in folders that cannot be read keep their\nstate (UNREADABLE). Dates taken and video lengths are read by the viewer.\n"
        }
        Some("list") => {
            "Usage: rosier list [--json]\n\nThe folders in the library, with how many of their files are there and missing.\n"
        }
        Some("info") => {
            "Usage: rosier info [--json]\n\nThe version, OS, where the database and caches are, what the library holds,\nwhether libmpv loads and whether rosier is running: what a bug report needs.\nIt never creates a database.\n"
        }
        Some("install-desktop") => {
            "Usage: rosier install-desktop\n\nAdds rosier to the application menu (Linux), or to the Start menu and to\nExplorer's Open with for pictures, videos and books (Windows). No file type's\ndefault app is changed.\n"
        }
        _ => {
            return format!(
                "rosier {}\n\n{USAGE}\n\nExit codes: 0 done, 1 failed, 2 wrong arguments, 3 not in the library,\n4 rosier is running or the database is busy.\n",
                env!("CARGO_PKG_VERSION")
            );
        }
    };
    detail.to_string()
}

/// The library database, which is ROSIER_DB, or in rosier's data folder.
///
/// On Windows, until the viewer has copied it there, it is the library earlier
/// versions kept elsewhere (see `dirs::legacy_rosier_data`), so commands read
/// it in place.
pub fn database_path() -> PathBuf {
    std::env::var_os("ROSIER_DB").map_or_else(
        || crate::dirs::library_in(&crate::dirs::legacy_rosier_data(), &crate::dirs::rosier_data()).join("rosier.db"),
        PathBuf::from,
    )
}

/// The library database for the viewer. On Windows, a library that earlier
/// versions kept elsewhere is first copied into rosier's data folder, once (see
/// `dirs::copy_library`).
///
/// One viewer copies at a time, holding the old library's lock so no command
/// writes to it meanwhile. A second one started at once waits, then finds the
/// copy. While an older rosier still has the old library open, or the copy
/// fails, it is used where it is.
pub fn viewer_database_path() -> PathBuf {
    if std::env::var_os("ROSIER_DB").is_none() {
        let (old, new) = (crate::dirs::legacy_rosier_data(), crate::dirs::rosier_data());
        // With nowhere lasting to put it (no LOCALAPPDATA nor HOME), an old
        // library stays where it is rather than going to the temporary folder.
        if !new.starts_with(std::env::temp_dir())
            && crate::dirs::old_library(&old, &new).is_some()
            && let Err(e) = copy_old_library(&old, &new)
        {
            eprintln!("rosier: kept the library where it was: {e:#}");
        }
    }
    database_path()
}

fn copy_old_library(old: &[PathBuf], new: &Path) -> Result<()> {
    std::fs::create_dir_all(new)?;
    // A lock of its own: one viewer copies at a time, and one that waited
    // does not then wait on the library the first one has opened.
    let copying =
        OpenOptions::new().read(true).write(true).create(true).truncate(false).open(new.join("copying.lock"))?;
    copying.lock()?;
    // Another viewer may have copied it while this one waited.
    let Some(from) = crate::dirs::old_library(old, new) else { return Ok(()) };
    let _old_lock = database_lock(&from.join("rosier.db"), false)
        .map_err(|_| anyhow::anyhow!("an older rosier has it open in {}", from.display()))?;
    crate::dirs::copy_library(&from, new)?;
    eprintln!("rosier: copied the library from {} to {}", from.display(), new.display());
    Ok(())
}

/// `path` with its symlinks and relative parts resolved, also when the file or
/// its folders do not exist yet, so all names of one database share a lock.
fn resolved(path: &Path) -> Result<PathBuf> {
    match path.canonicalize() {
        Ok(p) => Ok(p),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // canonicalize cannot resolve a symlink whose DB has not been
            // created yet. Use its target now so the lock name stays stable.
            if path.symlink_metadata().is_ok_and(|md| md.file_type().is_symlink()) {
                let target = std::fs::read_link(path)?;
                return resolved(&path.parent().unwrap_or_else(|| Path::new(".")).join(target));
            }
            let absolute = std::path::absolute(path)?;
            let parent = absolute.parent().context("path has no parent")?;
            Ok(resolved(parent)?.join(absolute.file_name().context("path has no name")?))
        }
        Err(e) => Err(e.into()),
    }
}
fn lock_path(db: &Path) -> Result<PathBuf> {
    let mut p = resolved(db)?.into_os_string();
    p.push(".lock");
    Ok(p.into())
}

/// A lock on a database, given up when dropped.
///
/// Closing the file is not enough. A child process started at that moment has the
/// file open too until it runs its program, and the lock with it.
#[derive(Debug)]
pub struct Lock(File);

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// Takes the lock of the database `db`, shared or for one alone, and fails with
/// exit code 4 when another rosier holds it.
///
/// Keep the lock for the whole GUI session or CLI write. Never unlink it.
pub fn database_lock(db: &Path, shared: bool) -> Result<Lock> {
    let path = lock_path(db)?;
    std::fs::create_dir_all(path.parent().context("lock has no parent")?)?;
    let file = OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path)?;
    let result = if shared { file.try_lock_shared() } else { file.try_lock() };
    match result {
        Ok(()) => Ok(Lock(file)),
        Err(TryLockError::WouldBlock) => Err(failure(4, "close rosier before running this command: lock is held")),
        Err(TryLockError::Error(e)) => Err(e.into()),
    }
}

/// The boards, which one rosier at a time works on. It is let go of with the file.
#[derive(Debug)]
pub struct BoardsLock {
    _file: Option<File>,
    /// No other had it since this process had it last.
    pub same: bool,
}

/// Takes the boards of the database `db`, or None when another rosier has them. A
/// folder where no file can be locked does not keep anybody from the boards.
pub fn boards_lock(db: &Path) -> Option<BoardsLock> {
    use std::io::{Read as _, Seek as _, Write as _};
    // Whoever had it last has its name in it.
    static ME: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        format!("{} {}", std::process::id(), now.as_nanos())
    });
    let open = || -> Result<File> {
        let path = lock_path(db)?.with_file_name("boards.lock");
        std::fs::create_dir_all(path.parent().context("lock has no parent")?)?;
        Ok(OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path)?)
    };
    let Ok(mut file) = open() else { return Some(BoardsLock { _file: None, same: true }) };
    match file.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => return None,
        Err(TryLockError::Error(_)) => return Some(BoardsLock { _file: None, same: true }),
    }
    let mut last = String::new();
    let same = file.read_to_string(&mut last).is_ok() && last == *ME;
    if !same {
        let _ = file.set_len(0).and_then(|()| file.rewind()).and_then(|()| file.write_all(ME.as_bytes()));
    }
    Some(BoardsLock { _file: Some(file), same })
}

/// The viewer's share of the lock, held while it runs. It waits for a command
/// that is writing. If the lock file cannot be used at all (a read-only
/// folder), the viewer runs without it.
///
/// The first viewer on the database also forgets the folders that one before it
/// added in private mode and left there when it was killed. A second one does
/// not, as they may be the first's, still shown in it.
pub fn viewer_lock(db: &Path) -> Option<Lock> {
    let open = || -> Result<File> {
        let path = lock_path(db)?;
        std::fs::create_dir_all(path.parent().context("lock has no parent")?)?;
        Ok(OpenOptions::new().read(true).write(true).create(true).truncate(false).open(path)?)
    };
    let file = match open() {
        Ok(f) => f,
        Err(e) => {
            eprintln!("rosier: database lock: {e:#}");
            return None;
        }
    };
    let forget = || {
        if db.exists() && file.try_lock().is_ok() {
            if let Err(e) = crate::db::open(db).and_then(|c| crate::db::forget_private_sources(&c)) {
                log::warn!("forgetting the folders of a private session: {e:#}");
            }
            let _ = file.unlock();
        }
    };
    forget();
    match file.try_lock_shared() {
        Ok(()) => return Some(Lock(file)),
        Err(TryLockError::WouldBlock) => eprintln!("rosier: waiting for a running rosier command to finish"),
        Err(TryLockError::Error(e)) => {
            eprintln!("rosier: database lock: {e}");
            return None;
        }
    }
    // The command had the lock, so this viewer may still be the first.
    if file.lock_shared().is_ok() {
        let _ = file.unlock();
        forget();
    }
    file.lock_shared().map(|()| Lock(file)).map_err(|e| eprintln!("rosier: database lock: {e}")).ok()
}

fn gui_running(db: &Path) -> Result<bool> {
    let file = match OpenOptions::new().read(true).write(true).open(lock_path(db)?) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(anyhow::Error::from(e).context("reading DB lock")),
    };
    match file.try_lock() {
        Ok(()) => Ok(false),
        Err(TryLockError::WouldBlock) => match file.try_lock_shared() {
            Ok(()) => Ok(true), // Shared GUI owners; an exclusive CLI owner blocks both.
            Err(TryLockError::WouldBlock) => Ok(false),
            Err(TryLockError::Error(e)) => Err(e.into()),
        },
        Err(TryLockError::Error(e)) => Err(e.into()),
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Value {
    String(String),
    /// A path, whole in the JSON and as people write it in a table.
    Path(PathBuf),
    Number(u64),
    Bool(bool),
    Null,
    Array(Vec<Value>),
    Object(Vec<(String, Value)>),
}
impl From<&str> for Value {
    fn from(s: &str) -> Self {
        Self::String(s.into())
    }
}
impl From<String> for Value {
    fn from(s: String) -> Self {
        Self::String(s)
    }
}
impl Value {
    fn json(&self) -> String {
        match self {
            Self::String(s) => format!("\"{}\"", escape(s, true)),
            Self::Path(p) => format!("\"{}\"", escape(&p.to_string_lossy(), true)),
            Self::Number(n) => n.to_string(),
            Self::Bool(b) => b.to_string(),
            Self::Null => "null".into(),
            Self::Array(v) => format!("[{}]", v.iter().map(Self::json).collect::<Vec<_>>().join(",")),
            Self::Object(v) => format!(
                "{{{}}}",
                v.iter()
                    .map(|(k, v)| format!("{}:{}", Self::from(k.clone()).json(), v.json()))
                    .collect::<Vec<_>>()
                    .join(",")
            ),
        }
    }
    fn cell(&self) -> String {
        match self {
            Self::String(s) => escape(s, false),
            Self::Path(p) => escape(&crate::media::shown(p), false),
            Self::Null => "-".into(),
            _ => self.json(),
        }
    }
}

/// Escapes `s` for a JSON string or a table cell.
///
/// Control characters never reach the terminal, including DEL and C1 controls
/// (valid JSON Unicode escapes). A table leaves quotes and backslashes alone,
/// so a path in it can be copied into the next command.
fn escape(s: &str, json: bool) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    for c in s.chars() {
        match c {
            '"' if json => out.push_str("\\\""),
            '\\' if json => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out
}
fn path_value(p: &Path) -> Value {
    Value::Path(p.to_path_buf())
}
fn number(n: i64) -> Value {
    Value::Number(n as u64)
}

struct Output {
    headers: Vec<&'static str>,
    rows: Vec<Vec<Value>>,
    object: bool,
    code: u8,
}
impl Output {
    fn new(headers: &[&'static str]) -> Self {
        Self { headers: headers.to_vec(), rows: vec![], object: false, code: 0 }
    }
    fn json(&self) -> Value {
        if self.object {
            Value::Object(
                self.rows
                    .iter()
                    .map(|r| {
                        let Value::String(key) = &r[0] else { unreachable!() };
                        (key.clone(), r[1].clone())
                    })
                    .collect(),
            )
        } else {
            Value::Array(
                self.rows
                    .iter()
                    .map(|r| {
                        Value::Object(self.headers.iter().zip(r).map(|(k, v)| (k.to_string(), v.clone())).collect())
                    })
                    .collect(),
            )
        }
    }
    fn table(&self) -> String {
        let mut rows = vec![self.headers.iter().map(|s| s.to_uppercase()).collect::<Vec<_>>()];
        rows.extend(self.rows.iter().map(|r| r.iter().map(Value::cell).collect()));
        let widths: Vec<_> =
            (0..self.headers.len()).map(|i| rows.iter().map(|r| r[i].chars().count()).max().unwrap_or(0)).collect();
        let mut out = String::new();
        for row in rows {
            for (i, s) in row.iter().enumerate() {
                out.push_str(s);
                if i + 1 < row.len() {
                    out.push_str(&" ".repeat(widths[i] - s.chars().count() + 2));
                }
            }
            out.push('\n');
        }
        out
    }
}

fn cache_usage(root: &Path) -> Result<(u64, u64)> {
    let mut count = (0, 0);
    let entries = match std::fs::read_dir(root) {
        Ok(e) => e,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(count),
        Err(e) => return Err(e.into()),
    };
    for entry in entries {
        let entry = entry?;
        // DirEntry metadata does not follow symlinks. A viewer at work
        // renames what it has just written.
        let md = match entry.metadata() {
            Ok(md) => md,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.into()),
        };
        if md.is_dir() {
            let sub = cache_usage(&entry.path())?;
            count.0 += sub.0;
            count.1 += sub.1;
        } else if md.is_file() {
            count.0 += 1;
            count.1 += md.len();
        }
    }
    Ok(count)
}

fn info(path: &Path) -> Result<Output> {
    let mut out = Output::new(&["field", "value"]);
    out.object = true;
    let mut put = |k: &str, v: Value| out.rows.push(vec![k.into(), v]);
    put("version", env!("CARGO_PKG_VERSION").into());
    put("os", std::env::consts::OS.into());
    put("architecture", std::env::consts::ARCH.into());
    put("database", path_value(path));
    put("session", path_value(&crate::session::file(path)));
    put("language", path_value(&crate::dirs::lang_file(path)));
    let cache = crate::dirs::cache_root();
    put("cache", path_value(&cache));
    if path.try_exists()? {
        let mut conn = db::open_read_only(path)?;
        let tx = conn.transaction()?;
        put("database_status", "created".into());
        for (k, v) in db::counts(&tx)? {
            put(k, number(v));
        }
    } else {
        put("database_status", "not created".into());
    }
    let (files, bytes) = cache_usage(&cache)?;
    put("cache_files", Value::Number(files));
    put("cache_bytes", Value::Number(bytes));
    put("libmpv_loadable", Value::Bool(crate::mpv::can_load()));
    put("gui_running", Value::Bool(gui_running(path)?));
    Ok(out)
}

fn targets(conn: &rusqlite::Connection, paths: &[PathBuf]) -> Result<Vec<db::Source>> {
    let sources = db::sources(conn)?;
    if paths.is_empty() {
        return Ok(sources);
    }
    let mut selected = Vec::new();
    for path in paths {
        // Exact stored paths remain removable even when their parents cannot
        // be accessed (an offline mount or changed directory permissions).
        // On Windows they are stored in the verbatim form, and `list` shows them
        // as people write them.
        let written = path.display().to_string();
        let source = if let Some(source) =
            sources.iter().find(|s| s.path == *path || (cfg!(windows) && crate::media::shown(&s.path) == written))
        {
            source
        } else {
            let normalized = resolved(path)?;
            sources
                .iter()
                .find(|s| s.path == normalized)
                .ok_or_else(|| failure(3, format!("unregistered source: {}", path.to_string_lossy())))?
        };
        if !selected.iter().any(|s: &db::Source| s.id == source.id) {
            selected.push(source.clone());
        }
    }
    Ok(selected)
}

fn execute(command: &Command, path: &Path) -> Result<Output> {
    if command.name == "info" {
        return info(path);
    }
    if command.name == "list" {
        if !path.try_exists()? {
            return Err(failure(3, "database not created"));
        }
        let conn = db::open_read_only(path)?;
        let mut out = Output::new(&["path", "present", "missing"]);
        // Not those a viewer shows in private mode, here either.
        let private = db::private_elsewhere(&conn, &[])?;
        for s in db::source_counts(&conn)?.into_iter().filter(|s| !private.contains(&s.source.path)) {
            out.rows.push(vec![path_value(&s.source.path), number(s.present), number(s.missing)]);
        }
        return Ok(out);
    }
    // Validate before creating a DB or changing any source.
    let paths = if command.name == "add" {
        command
            .paths
            .iter()
            .map(|p| {
                anyhow::ensure!(p.metadata()?.is_dir(), "not a directory: {}", escape(&crate::media::shown(p), false));
                Ok(p.canonicalize()?)
            })
            .collect::<Result<Vec<_>>>()?
    } else {
        command.paths.clone()
    };
    let _lock = database_lock(path, false)?;
    if command.name != "add" && !path.try_exists()? {
        if command.name == "scan" && paths.is_empty() {
            return Ok(Output::new(&["path", "added", "changed", "missing", "error"]));
        }
        return Err(failure(3, "database not created"));
    }
    let mut conn = if command.dry_run { db::open_read_only(path)? } else { db::open(path)? };
    match command.name.as_str() {
        "add" => {
            let mut out = Output::new(&["path", "result"]);
            // add_source owns its transaction; report each requested path.
            for p in paths {
                db::add_source(&conn, &p)?;
                out.rows.push(vec![path_value(&p), "registered or already covered".into()]);
            }
            Ok(out)
        }
        "remove" => {
            let sources = targets(&conn, &paths)?;
            let tx = conn.transaction()?;
            let mut gone = Vec::new();
            let mut out =
                Output::new(&["path", "items", "ratings", "favorites", "watch_records", "heat_records", "dry_run"]);
            for s in sources {
                let mut row = vec![path_value(&s.path)];
                row.extend(db::removal_counts(&tx, s.id)?.into_iter().map(|(_, n)| number(n)));
                row.push(Value::Bool(command.dry_run));
                out.rows.push(row);
                if !command.dry_run {
                    gone.extend(db::remove_source(&tx, s.id)?);
                }
            }
            tx.commit()?;
            gone.iter().for_each(crate::thumb::forget);
            Ok(out)
        }
        "scan" => {
            let sources = targets(&conn, &paths)?;
            let mut out = Output::new(&["path", "added", "changed", "missing", "unreadable", "error"]);
            for s in sources {
                match db::sync_source(&mut conn, &s) {
                    Ok(stats) => out.rows.push({
                        stats.gone.iter().for_each(crate::thumb::forget);
                        if stats.unreadable > 0 {
                            eprintln!(
                                "rosier: {}: could not read {} folders or files; their items were left as they were",
                                escape(&crate::media::shown(&s.path), false),
                                stats.unreadable
                            );
                        }
                        vec![
                            path_value(&s.path),
                            Value::Number(stats.added as u64),
                            Value::Number(stats.changed as u64),
                            Value::Number(stats.missing as u64),
                            Value::Number(stats.unreadable as u64),
                            Value::Null,
                        ]
                    }),
                    Err(e) => {
                        out.code = out.code.max(exit_code(&e));
                        eprintln!(
                            "rosier: {}: {}",
                            escape(&crate::media::shown(&s.path), false),
                            escape(&format!("{e:#}"), false)
                        );
                        out.rows.push(vec![
                            path_value(&s.path),
                            Value::Null,
                            Value::Null,
                            Value::Null,
                            Value::Null,
                            format!("{e:#}").into(),
                        ]);
                    }
                }
            }
            Ok(out)
        }
        _ => unreachable!(),
    }
}

pub fn run(command: &Command) -> u8 {
    match execute(command, &database_path()) {
        Ok(out) => {
            if command.json {
                println!("{}", out.json().json());
            } else {
                print!("{}", out.table());
            }
            out.code
        }
        Err(e) => report_error(&e, command.json),
    }
}

pub fn report_error(error: &anyhow::Error, json: bool) -> u8 {
    let code = exit_code(error);
    eprintln!("rosier: {}", escape(&format!("{error:#}"), false));
    if json {
        println!(
            "{}",
            Value::Object(vec![
                ("error".into(), format!("{error:#}").into()),
                ("code".into(), Value::Number(code.into())),
            ])
            .json()
        );
    }
    code
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_old_library_an_older_viewer_has_open_is_not_copied() {
        let root = crate::test_dir::TempDir::new("copy-lock");
        let (old, new) = (root.join("old"), root.join("new"));
        std::fs::create_dir_all(&old).unwrap();
        crate::db::add_source(&crate::db::open(&old.join("rosier.db")).unwrap(), &root.join("Pictures")).unwrap();
        let olds = [old.clone()];
        // An older rosier holds its share of the old library's lock.
        let viewer = viewer_lock(&old.join("rosier.db")).unwrap();
        assert!(copy_old_library(&olds, &new).is_err());
        assert!(!new.join("rosier.db").exists(), "left where it is while in use");
        drop(viewer);
        copy_old_library(&olds, &new).unwrap();
        assert_eq!(crate::db::sources(&crate::db::open(&new.join("rosier.db")).unwrap()).unwrap().len(), 1);
        // A second viewer, started while the first has the copy open, finds
        // it and copies nothing (and does not wait for the first to close).
        let first = viewer_lock(&new.join("rosier.db")).unwrap();
        copy_old_library(&olds, &new).unwrap();
        drop(first);
    }
    use crate::{Command as MainCommand, parse_args};

    fn args(v: &[&str]) -> Vec<OsString> {
        v.iter().map(OsString::from).collect()
    }

    #[test]
    fn parsing_commands_options_and_literal_paths() {
        assert_eq!(parse_args(args(&[])).unwrap(), MainCommand::Open(vec![]));
        for name in COMMANDS {
            for option in ["-h", "--help"] {
                assert_eq!(parse_args(args(&[name, option])).unwrap(), MainCommand::Help(Some((*name).into())));
            }
            let p = format!("./{name}");
            assert_eq!(parse_args(args(&[&p])).unwrap(), MainCommand::Open(vec![p.into()]));
        }
        assert_eq!(parse_args(args(&["--version"])).unwrap(), MainCommand::Version);
        assert_eq!(parse_args(args(&["-V"])).unwrap(), MainCommand::Version);
        assert_eq!(parse_args(args(&["--help"])).unwrap(), MainCommand::Help(None));
        assert_eq!(parse_args(args(&["--", "-photo"])).unwrap(), MainCommand::Open(vec!["-photo".into()]));
        for invalid in [
            vec!["add"],
            vec!["remove"],
            vec!["list", "folder"],
            vec!["info", "-j"],
            vec!["scan", "--dry-run"],
            vec!["add", "--json", "."],
            vec!["remove", "--json", "."],
            vec!["install-desktop", "extra"],
            vec!["--version", "extra"],
            vec!["--wat"],
            vec!["scaaan"],
        ] {
            assert_eq!(exit_code(&parse_args(args(&invalid)).unwrap_err()), 2, "{invalid:?}");
        }
        let c = parse("scan", &args(&["a", "--json", "b", "--", "--json"])).unwrap();
        assert!(c.json);
        assert_eq!(c.paths, vec![PathBuf::from("a"), "b".into(), "--json".into()]);
        assert!(parse("remove", &args(&["--dry-run", "a"])).unwrap().dry_run);
    }

    #[test]
    fn json_and_table_escape_control_characters() {
        assert_eq!(
            Value::from("a\n\r\t\"\\\0\x1b\x7f\u{85}日本語").json(),
            "\"a\\n\\r\\t\\\"\\\\\\u0000\\u001b\\u007f\\u0085日本語\""
        );
        let mut out = Output::new(&["path", "present"]);
        out.rows.push(vec!["a\nb".into(), Value::Number(2)]);
        assert_eq!(out.table(), "PATH  PRESENT\na\\nb  2\n");
        assert_eq!(out.json().json(), "[{\"path\":\"a\\nb\",\"present\":2}]");
        // A path in the table can be copied into the next command. In the
        // JSON it is escaped, as JSON is.
        let mut out = Output::new(&["path"]);
        out.rows.push(vec![path_value(Path::new(r"\\?\C:\Photos"))]);
        let shown = if cfg!(windows) { r"C:\Photos" } else { r"\\?\C:\Photos" };
        assert_eq!(out.table(), format!("PATH\n{shown}\n"));
        assert_eq!(out.json().json(), r#"[{"path":"\\\\?\\C:\\Photos"}]"#);
        assert_eq!(Output::new(&["path", "present"]).json().json(), "[]");
    }

    /// One rewritten within the same second at the same size has the same name
    /// in the cache.
    #[test]
    fn scan_deletes_the_thumbnail_of_a_file_written_over() {
        use std::time::{Duration, UNIX_EPOCH};
        let root = crate::test_dir::TempDir::new("cli-scan-thumb");
        let (db, dir) = (root.join("rosier.db"), root.join("photos"));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.bmp");
        let write = |gray: u8, ns: u32| {
            image::RgbImage::from_pixel(8, 8, image::Rgb([gray; 3])).save(&file).unwrap();
            let at = UNIX_EPOCH + Duration::new(1_700_000_000, ns);
            File::options().write(true).open(&file).unwrap().set_modified(at).unwrap();
        };
        write(10, 100_000_000);
        execute(&parse("add", &[dir.into()]).unwrap(), &db).unwrap();
        execute(&parse("scan", &[]).unwrap(), &db).unwrap();
        let entry = || crate::db::present_items(&crate::db::open(&db).unwrap()).unwrap().remove(0);
        crate::thumb::make(&entry(), crate::thumb::SQUARE_PX).unwrap();
        assert!(crate::thumb::cached(&entry(), crate::thumb::SQUARE_PX).is_some());
        write(200, 200_000_000);
        execute(&parse("scan", &[]).unwrap(), &db).unwrap();
        assert!(crate::thumb::cached(&entry(), crate::thumb::SQUARE_PX).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn dangling_database_symlink_keeps_the_same_lock_after_creation() {
        let root = crate::test_dir::TempDir::new("dangling-lock");
        let db = root.join("library.db");
        let alias = root.join("alias.db");
        std::os::unix::fs::symlink("library.db", &alias).unwrap();
        let guard = database_lock(&alias, true).unwrap();
        std::fs::write(&db, []).unwrap();
        assert!(gui_running(&db).unwrap());
        assert_eq!(exit_code(&database_lock(&db, false).unwrap_err()), 4);
        drop(guard);
        assert!(!gui_running(&alias).unwrap());
    }

    #[test]
    fn the_viewer_waits_for_a_writing_command_then_shares_the_lock() {
        let root = crate::test_dir::TempDir::new("viewer-lock");
        let db = root.join("library.db");
        let writer = database_lock(&db, false).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let path = db.clone();
        let viewer = std::thread::spawn(move || {
            let lock = viewer_lock(&path);
            tx.send(()).unwrap();
            lock
        });
        assert!(rx.recv_timeout(std::time::Duration::from_millis(200)).is_err(), "waits while the command writes");
        drop(writer);
        rx.recv_timeout(std::time::Duration::from_secs(5)).unwrap();
        let held = viewer.join().unwrap();
        assert!(held.is_some());
        assert!(gui_running(&db).unwrap());
        assert_eq!(exit_code(&database_lock(&db, false).unwrap_err()), 4);
        drop(held);
    }

    #[test]
    fn only_the_first_viewer_forgets_a_private_folder_left_behind() {
        let root = crate::test_dir::TempDir::new("viewer-private");
        let db = root.join("rosier.db");
        std::fs::create_dir_all(root.join("secret")).unwrap();
        let conn = crate::db::open(&db).unwrap();
        let first = viewer_lock(&db).unwrap();
        crate::db::add_source_in(&conn, &root.join("secret"), true).unwrap();
        let second = viewer_lock(&db).unwrap();
        assert_eq!(crate::db::sources(&conn).unwrap().len(), 1, "the first viewer still shows it");
        // Both gone without quitting: the next start forgets it.
        drop(first);
        drop(second);
        let next = viewer_lock(&db).unwrap();
        assert!(crate::db::sources(&conn).unwrap().is_empty());
        drop(next);
        // Also when a command is writing as it starts.
        crate::db::add_source_in(&conn, &root.join("secret"), true).unwrap();
        let writer = database_lock(&db, false).unwrap();
        let path = db;
        let waiting = std::thread::spawn(move || viewer_lock(&path));
        std::thread::sleep(std::time::Duration::from_millis(100));
        drop(writer);
        assert!(waiting.join().unwrap().is_some());
        assert!(crate::db::sources(&conn).unwrap().is_empty());
        drop(conn);
    }

    #[test]
    fn exit_codes_survive_context() {
        for code in 1..=4 {
            assert_eq!(exit_code(&failure(code, "test").context("context")), code);
        }
        for code in [rusqlite::ffi::SQLITE_BUSY, rusqlite::ffi::SQLITE_LOCKED] {
            let e = anyhow::Error::new(rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(code), None))
                .context("query");
            assert_eq!(exit_code(&e), 4);
        }
        assert_eq!(exit_code(&anyhow::anyhow!("ordinary error")), 1);
    }
}
