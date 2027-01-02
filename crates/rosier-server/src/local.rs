//! Owner-only administration files. SQLite and all library rows belong to rosier-store.

use std::fs::{self, File, TryLockError};
use std::io::ErrorKind;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use tempfile::NamedTempFile;

#[derive(Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub bind: SocketAddr,
    pub workers: usize,
    pub scan_interval_secs: u64,
    pub credential_env: Option<String>,
    pub proxy: Option<crate::gateway::Proxy>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            bind: (Ipv4Addr::LOCALHOST, 8787).into(),
            workers: 2,
            scan_interval_secs: 300,
            credential_env: None,
            proxy: None,
        }
    }
}

impl Config {
    pub fn init(path: &Path) -> Result<()> {
        if !path.try_exists()? {
            let parent = std::path::absolute(path)?;
            fs::create_dir_all(parent.parent().context("missing config directory")?)?;
            let temp = json_file(path, &Self::default())?;
            if let Err(e) = temp.persist_noclobber(path)
                && e.error.kind() != ErrorKind::AlreadyExists
            {
                return Err(e.into());
            }
        }
        Self::read(path)?;
        Ok(())
    }

    pub fn read(path: &Path) -> Result<Self> {
        let config: Self = read_json(path)?.context("missing config, run init with --config FILE")?;
        ensure!(config.bind.ip().is_loopback(), "use a loopback bind address");
        ensure!((1..=32).contains(&config.workers), "set workers between 1 and 32");
        ensure!(config.scan_interval_secs > 0, "set a positive scan_interval_secs");
        Ok(config)
    }

    pub fn check_credentials(&self) -> Result<()> {
        if let Some(key) = &self.credential_env {
            ensure!(
                !key.is_empty() && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'),
                "credential_env must name an environment variable"
            );
            ensure!(
                std::env::var_os(key).is_some_and(|v| !v.is_empty()),
                "missing credential, set the variable named by credential_env"
            );
        }
        Ok(())
    }
}

pub fn check_file(path: &Path, writable: bool) -> Result<()> {
    let metadata = fs::symlink_metadata(path).context("check file permissions")?;
    ensure!(metadata.is_file(), "expected a regular file");
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;
        ensure!(metadata.uid() == rustix::process::geteuid().as_raw(), "run as the file owner or correct ownership");
        ensure!(metadata.mode() & 0o022 == 0, "remove group and other write permissions (chmod go-w)");
        ensure!(metadata.mode() & 0o400 != 0, "grant the owner read permission");
        if writable {
            ensure!(metadata.nlink() == 1, "use one database name, remove hard links before serving");
        }
    }
    ensure!(!writable || !metadata.permissions().readonly(), "grant the owner write permission");
    Ok(())
}

pub fn read_json<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    if !path.try_exists()? {
        return Ok(None);
    }
    check_file(path, false)?;
    let data = fs::read(path)?;
    // Parser messages can contain actual input, including credentials.
    serde_json::from_slice(&data)
        .map(Some)
        .map_err(|e| anyhow::anyhow!("invalid JSON or unknown setting at line {} column {}", e.line(), e.column()))
}

fn json_file(path: &Path, value: &impl Serialize) -> Result<NamedTempFile> {
    let dir = path.parent().context("missing parent directory")?;
    let mut temp = NamedTempFile::new_in(dir).context("check directory ownership, write permission and free space")?;
    serde_json::to_writer_pretty(&mut temp, value)?;
    Ok(temp)
}

pub fn publish(path: &Path, value: &impl Serialize, durable: bool) -> Result<()> {
    let temp = json_file(path, value)?;
    if durable {
        temp.as_file().sync_all()?;
    }
    temp.persist(path)?;
    #[cfg(unix)]
    if durable {
        File::open(path.parent().context("missing parent directory")?)?.sync_all()?;
    }
    Ok(())
}

pub fn beside(database: &Path, suffix: &str) -> PathBuf {
    let mut name = database.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

pub fn lock_file(path: &Path) -> Result<File> {
    let mut options = File::options();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let file =
        options.open(path).context("cannot open lock, check library directory ownership and write permission")?;
    check_file(path, true)?;
    Ok(file)
}

/// Never unlink a lock file. Even after a crash, every contender locks the same inode.
pub fn claim(database: &Path) -> Result<Option<File>> {
    let lock = lock_file(&beside(database, ".server.lock"))?;
    match lock.try_lock() {
        Ok(()) => Ok(Some(lock)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => bail!("cannot lock library for service: {e}"),
    }
}

/// WAL needs local shared memory. For init, check the nearest existing
/// ancestor before creating any directories. Media can live elsewhere.
pub fn check_database_location(database: &Path) -> Result<()> {
    let absolute = std::path::absolute(database)?;
    let mut path = absolute.as_path();
    while !path.try_exists()? {
        path = path.parent().context("no parent for the database")?;
    }
    #[cfg(target_os = "linux")]
    ensure!(
        !network_filesystem(rustix::fs::statfs(path)?.f_type as u32),
        "keep the SQLite library on a local filesystem"
    );
    #[cfg(windows)]
    ensure!(
        !path.canonicalize()?.as_os_str().to_string_lossy().starts_with(r"\\?\UNC\"),
        "keep the SQLite library on a local filesystem"
    );
    Ok(())
}

#[cfg(target_os = "linux")]
fn network_filesystem(kind: u32) -> bool {
    // linux/magic.h, in order NFS, SMB, CIFS, SMB2, AFS, kAFS, Ceph, Coda and 9p.
    matches!(
        kind,
        0x6969 | 0x517b | 0xff534d42 | 0xfe534d42 | 0x5346414f | 0x6b414653 | 0xc36400 | 0x73757245 | 0x01021997
    )
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn refuse_known_network_filesystems_for_the_index() {
    for kind in [rustix::fs::NFS_SUPER_MAGIC as u32, 0xff534d42, 0xfe534d42, 0xc36400] {
        assert!(network_filesystem(kind));
    }
    assert!(!network_filesystem(0xef53)); // ext4
}
