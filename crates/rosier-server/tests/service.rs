//! Black-box tests. No desktop executable, display, user config or external listener.
#![cfg(unix)]
#![expect(clippy::unwrap_used, reason = "a missing file, failed child or malformed response fails the test")]

use std::fs::{self, File};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::PathBuf;
use std::process::{Child, Command};
use std::thread;
use std::time::{Duration, Instant};

use rosier_store as store;
use serde_json::{Value, json};
use tempfile::TempDir;

struct Fixture {
    dir: TempDir,
    database: PathBuf,
    config: PathBuf,
}

fn wait_for(mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(12), "timed out waiting for service");
        thread::sleep(Duration::from_millis(15));
    }
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let database = dir.path().join("library.db");
        let config = dir.path().join("config.json");
        let fixture = Self { dir, database, config };
        fixture.ok(&["init"]);
        let mut settings: Value = serde_json::from_slice(&fs::read(&fixture.config).unwrap()).unwrap();
        let mut bind: SocketAddr = settings["bind"].as_str().unwrap().parse().unwrap();
        assert!(bind.ip().is_loopback());
        // Keep the generated interface, let the OS assign a port for parallel tests.
        bind.set_port(0);
        settings["bind"] = json!(bind);
        fixture.configure(settings);
        fixture
    }

    fn configure(&self, value: Value) {
        fs::write(&self.config, value.to_string()).unwrap();
    }

    fn command(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_rosier-server"));
        cmd.env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("ROSIER_TEST_CREDENTIAL")
            .env("HOME", self.dir.path())
            .env("ROSIER_SERVER_DATABASE", &self.database)
            .env("ROSIER_SERVER_CONFIG", &self.config);
        cmd
    }

    fn ok(&self, args: &[&str]) -> String {
        let out = self.command().args(args).output().unwrap();
        assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap()
    }

    fn error(&self, args: &[&str], message: &str) {
        let out = self.command().args(args).output().unwrap();
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert!(!out.status.success() && stderr.contains(message), "{args:?}: {stderr}");
    }

    fn share(&self, name: &str) -> PathBuf {
        let path = self.dir.path().join(name);
        fs::create_dir(&path).unwrap();
        self.ok(&["source", "share", path.to_str().unwrap()]);
        path.canonicalize().unwrap()
    }

    fn status(&self) -> Value {
        serde_json::from_str(&self.ok(&["status"])).unwrap()
    }

    fn start(&self) -> Service {
        let log = self.dir.path().join("log");
        let child = self.command().arg("serve").stderr(File::create(&log).unwrap()).spawn().unwrap();
        let mut service = Service { child, log, address: ([127, 0, 0, 1], 0).into() };
        wait_for(|| {
            assert!(service.child.try_wait().unwrap().is_none(), "{}", service.logs());
            let Ok(data) = fs::read(self.dir.path().join("library.db.server-status.json")) else { return false };
            let status: Value = serde_json::from_slice(&data).unwrap();
            if status["pid"] != service.child.id() || status["listen"].is_null() {
                return false;
            }
            service.address = status["listen"].as_str().unwrap().parse().unwrap();
            true
        });
        assert!(service.address.ip().is_loopback());
        service.request("GET", "/readyz", 200);
        service
    }
}

struct Service {
    child: Child,
    log: PathBuf,
    address: SocketAddr,
}

impl Service {
    fn logs(&self) -> String {
        fs::read_to_string(&self.log).unwrap()
    }

    fn request(&self, method: &str, path: &str, status: u16) -> String {
        let mut stream = TcpStream::connect_timeout(&self.address, Duration::from_secs(2)).unwrap();
        stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        write!(stream, "{method} {path} HTTP/1.1\r\nHost: localhost\r\nAuthorization: Bearer secret-value\r\nCookie: private-cookie\r\nX-Request-ID: untrusted\r\nConnection: close\r\n\r\n").unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        let (headers, body) = response.split_once("\r\n\r\n").unwrap();
        assert!(headers.starts_with(&format!("HTTP/1.1 {status} ")), "{response}");
        assert!(body.is_empty() && !headers.contains("private-cookie") && !headers.contains("untrusted"));
        headers.lines().find_map(|line| line.strip_prefix("x-request-id: ")).unwrap().to_owned()
    }

    fn signal(&self, signal: &str) {
        let exit = Command::new("kill").args([signal, &self.child.id().to_string()]).status().unwrap();
        assert!(exit.success());
    }

    fn stop(&mut self, signal: &str) {
        self.signal(signal);
        self.wait();
    }

    fn wait(&mut self) {
        wait_for(|| self.child.try_wait().unwrap().is_some());
        assert!(self.child.wait().unwrap().success(), "{}", self.logs());
        assert!(TcpStream::connect(self.address).is_err());
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn unattended_commands_require_explicit_server_files() {
    let f = Fixture::new();
    let desktop = f.dir.path().join("desktop.db");
    let mut cmd = f.command();
    cmd.env_remove("ROSIER_SERVER_DATABASE").env_remove("ROSIER_SERVER_CONFIG").env("ROSIER_DB", &desktop);
    let init = cmd.arg("init").output().unwrap();
    assert!(!init.status.success());
    assert!(!desktop.exists());
    let check = f.command().env_remove("ROSIER_SERVER_CONFIG").arg("check-config").output().unwrap();
    assert!(!check.status.success());
    let check = f
        .command()
        .env_remove("ROSIER_SERVER_DATABASE")
        .env_remove("ROSIER_SERVER_CONFIG")
        .arg("--database")
        .arg(&f.database)
        .arg("--config")
        .arg(&f.config)
        .arg("check-config")
        .output()
        .unwrap();
    assert!(check.status.success());
}

#[test]
fn fresh_install_exposes_only_empty_probes_and_logs_generated_ids() {
    let f = Fixture::new();
    let before = f.ok(&["info"]);
    assert_eq!(before, f.ok(&["init"]));
    assert_eq!(before, f.ok(&["migrate"]));
    assert_eq!(f.ok(&["check-config"]), "ok\n");
    let mut service = f.start();
    let live = service.request("GET", "/livez?text=private-query", 200);
    let ready = service.request("GET", "/readyz", 200);
    assert_ne!(live, ready);
    for path in ["/", "/api/v1/library", "/api/v1/sources", "/private-name.jpg", "/status", "/source/list"] {
        service.request("GET", path, 404);
    }
    service.request("POST", "/source/share", 404);
    service.request("POST", "/readyz", 405);
    let mut stalled = TcpStream::connect(service.address).unwrap();
    stalled.write_all(b"GET /readyz HTTP/1.1\r\n").unwrap();
    service.stop("-TERM");
    let logs = service.logs();
    assert!(
        logs.lines()
            .map(|s| serde_json::from_str::<Value>(s).unwrap())
            .any(|line| line["fields"]["request_id"] == live)
    );
    for secret in ["private", "untrusted", "secret-value", f.dir.path().to_str().unwrap()] {
        assert!(!logs.contains(secret), "{logs}");
    }
    assert_eq!(f.status()["running"], false);
}

#[test]
fn lock_survives_aliases_and_is_released_on_kill_and_normal_stop() {
    let f = Fixture::new();
    let source = f.share("originals");
    fs::write(source.join("new.jpg"), b"unchanged").unwrap();
    let db = store::open(&f.database).unwrap();
    let tx = db.immediate().unwrap();
    let mut server = f.start();
    wait_for(|| server.logs().contains("writing scan"));
    let link = f.dir.path().join("alias.db");
    symlink(&f.database, &link).unwrap();
    f.error(&["serve", "--database", link.to_str().unwrap()], &format!("PID {}", server.child.id()));
    server.child.kill().unwrap();
    assert!(!server.child.wait().unwrap().success());
    tx.commit().unwrap();
    let mut restarted = f.start();
    wait_for(|| f.ok(&["info"]).contains("present=1\n"));
    restarted.stop("-INT");
    f.start().stop("-TERM");
    assert_eq!(fs::read(source.join("new.jpg")).unwrap(), b"unchanged");
}

#[test]
fn stop_finishes_admitted_writes_and_cancels_queued_scans() {
    let f = Fixture::new();
    f.configure(json!({"workers": 1, "bind": "127.0.0.1:0"}));
    for name in ["first", "second"] {
        fs::write(f.share(name).join("a.jpg"), b"a").unwrap();
    }
    let db = store::open(&f.database).unwrap();
    let tx = db.immediate().unwrap();
    let mut server = f.start();
    wait_for(|| server.logs().contains("writing scan"));
    server.signal("-TERM");
    wait_for(|| TcpStream::connect(server.address).is_err());
    tx.commit().unwrap();
    server.wait();
    assert_eq!(store::present_items(&db).unwrap().len(), 1);
    let mut server = f.start();
    wait_for(|| f.status()["completed"] == 2);
    server.stop("-INT");
    assert_eq!(store::present_items(&db).unwrap().len(), 2);
}

#[test]
fn readiness_tracks_library_access_separately_from_liveness() {
    let f = Fixture::new();
    let mut server = f.start();
    fs::set_permissions(&f.database, fs::Permissions::from_mode(0o400)).unwrap();
    wait_for(|| server.logs().contains("\"ready\":false"));
    server.request("GET", "/livez", 200);
    server.request("GET", "/readyz", 503);
    fs::set_permissions(&f.database, fs::Permissions::from_mode(0o600)).unwrap();
    wait_for(|| server.logs().contains("\"ready\":true"));
    server.request("GET", "/readyz", 200);
    server.stop("-TERM");
}

#[test]
fn busy_write_is_reported_locally_and_can_be_retried() {
    let f = Fixture::new();
    fs::write(f.share("photos").join("a.png"), b"a").unwrap();
    let db = store::open(&f.database).unwrap();
    let tx = db.immediate().unwrap();
    let mut server = f.start();
    wait_for(|| f.status()["busy_writes"] == 1);
    assert_eq!(f.status()["failed"], 1);
    tx.commit().unwrap();
    f.ok(&["source", "rescan"]);
    wait_for(|| f.status()["completed"] == 1);
    server.stop("-TERM");
}

#[test]
fn unsupported_library_fails_before_binding() {
    let f = Fixture::new();
    // SQLite stores user_version as a big-endian integer at offset 60.
    let mut bytes = fs::read(&f.database).unwrap();
    bytes[60..64].copy_from_slice(&99_i32.to_be_bytes());
    fs::write(&f.database, &bytes).unwrap();
    f.error(&["serve"], "unsupported Rosier user_version 99");
    assert_eq!(fs::read(&f.database).unwrap(), bytes);
}

#[test]
fn rescan_tracks_changes_but_never_unshared_private_hidden_or_linked_folders() {
    let f = Fixture::new();
    let shared = f.share("shared");
    let hidden = shared.join("hidden");
    let private = f.dir.path().join("private-session");
    let unshared = f.share("unshared");
    f.ok(&["source", "unshare", "2"]);
    f.error(&["source", "rescan", "2"], "not shared");
    fs::create_dir(&private).unwrap();
    fs::create_dir(&hidden).unwrap();
    let db = store::open(&f.database).unwrap();
    store::add_source_in(&db, &private, true).unwrap();
    store::set_excluded(&db, &hidden, true).unwrap();
    for dir in [&private, &hidden, &unshared] {
        fs::write(dir.join("private.jpg"), b"private").unwrap();
    }
    symlink(&unshared, shared.join("escape")).unwrap();
    f.error(&["source", "share", private.to_str().unwrap()], "non-overlapping");
    f.error(&["source", "share", f.dir.path().to_str().unwrap()], "non-overlapping");
    let list = f.ok(&["source", "list"]);
    assert!(
        list.contains("id=1 shared=true") && list.contains("id=2 shared=false") && !list.contains("private-session")
    );
    fs::write(shared.join("photo.jpg"), b"v1").unwrap();
    f.ok(&["source", "rescan"]);
    assert!(f.ok(&["info"]).contains("items=1\n"));
    let mut server = f.start();
    wait_for(|| f.status()["completed"] == 1);
    fs::write(shared.join("photo.jpg"), b"version two").unwrap();
    assert_eq!(f.ok(&["source", "rescan", "1"]), "queued\n");
    wait_for(|| store::present_items(&db).unwrap()[0].size == 11);
    f.ok(&["source", "unshare", "1"]);
    fs::write(shared.join("new.jpg"), b"new").unwrap();
    f.ok(&["source", "share", unshared.to_str().unwrap()]);
    wait_for(|| store::present_items(&db).unwrap().len() == 2);
    server.stop("-TERM");
    assert!(store::visible_item(&db, &shared.join("new.jpg")).unwrap().is_none());
    assert_eq!(store::private_elsewhere(&db, &[]).unwrap(), [private.canonicalize().unwrap()]);
    assert_eq!(fs::read(shared.join("photo.jpg")).unwrap(), b"version two");
    assert!(!server.logs().contains("private"));
}

#[test]
fn a_file_that_cannot_be_read_does_not_fail_the_scan_of_the_rest() {
    let f = Fixture::new();
    let shared = f.share("shared");
    fs::write(shared.join("photo.jpg"), b"photo").unwrap();
    let locked = shared.join("locked");
    fs::create_dir(&locked).unwrap();
    fs::write(locked.join("inside.jpg"), b"inside").unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o600)).unwrap();
    let scanned = f.command().args(["source", "rescan"]).output().unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(scanned.status.success(), "{}", String::from_utf8_lossy(&scanned.stderr));
    assert!(f.ok(&["info"]).contains("items=1\n"));
}

#[test]
fn offline_drive_keeps_index_and_retries_on_return() {
    let f = Fixture::new();
    f.configure(json!({"bind":"127.0.0.1:0", "scan_interval_secs": 1}));
    let root = f.share("drive");
    fs::write(root.join("a.png"), b"A").unwrap();
    let mut server = f.start();
    wait_for(|| f.status()["completed"] == 1);
    let away = f.dir.path().join("away");
    fs::rename(&root, &away).unwrap();
    f.ok(&["source", "rescan"]);
    wait_for(|| f.status()["failed"].as_u64().unwrap() >= 1);
    assert_eq!(f.status()["last_failed_source"], 1);
    assert!(f.ok(&["info"]).contains("present=1\n"));
    server.stop("-TERM");
    f.error(&["serve"], "mount the drive");
    f.error(&["check-config"], "source 1");
    fs::rename(away, &root).unwrap();
    let mut server = f.start();
    wait_for(|| f.status()["completed"] == 1);
    fs::write(root.join("b.png"), b"B").unwrap();
    wait_for(|| f.ok(&["info"]).contains("present=2\n"));
    server.stop("-INT");
}

#[test]
fn bounded_scans_leave_probes_responsive_while_sqlite_is_busy() {
    let f = Fixture::new();
    for n in 0..5 {
        let dir = f.share(&format!("root{n}"));
        fs::write(dir.join("test.png"), b"file").unwrap();
    }
    let db = store::open(&f.database).unwrap();
    let tx = db.immediate().unwrap();
    let mut server = f.start();
    wait_for(|| f.status()["active"] == 2);
    thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                for _ in 0..10 {
                    server.request("GET", "/readyz", 200);
                }
            });
        }
    });
    tx.commit().unwrap();
    wait_for(|| f.status()["completed"] == 5);
    let report = f.status();
    assert_eq!(report["peak"], 2);
    assert_eq!(report["workers"], 2);
    assert_eq!(report["saturated"], 2);
    assert_eq!(report["failed"], 0);
    assert!(report["available_bytes"].as_u64().unwrap() > 0);
    server.stop("-TERM");
}

#[test]
fn startup_refuses_unsafe_or_incomplete_configuration() {
    let f = Fixture::new();
    let occupied = TcpListener::bind("127.0.0.1:0").unwrap();
    f.error(&["serve", "--bind", &occupied.local_addr().unwrap().to_string()], "occupied port");
    f.error(&["serve", "--bind", "0.0.0.0:0"], "loopback");
    f.configure(json!({"workers": 0}));
    f.error(&["check-config"], "workers");
    f.configure(json!({"credential_env": "ROSIER_TEST_CREDENTIAL"}));
    f.error(&["serve"], "missing credential");
    f.configure(json!({}));
    fs::set_permissions(&f.database, fs::Permissions::from_mode(0o400)).unwrap();
    f.error(&["serve"], "permission");
    fs::set_permissions(&f.database, fs::Permissions::from_mode(0o600)).unwrap();
    fs::set_permissions(&f.config, fs::Permissions::from_mode(0o666)).unwrap();
    f.error(&["check-config"], "chmod");
}

#[test]
fn two_writers_refresh_without_holding_snapshots_through_a_crash() {
    let f = Fixture::new();
    let root = f.share("shared");
    let db = store::open(&f.database).unwrap();
    let private = f.dir.path().join("private");
    fs::create_dir(&private).unwrap();
    store::add_source_in(&db, &private, true).unwrap();
    fs::write(root.join("a.jpg"), b"a").unwrap();
    let before = db.data_version().unwrap();
    let mut server = f.start();
    wait_for(|| db.data_version().unwrap() != before);
    let id = store::present_items(&db).unwrap()[0].id;
    store::set_rating(&db, id, 4).unwrap();
    let hidden = root.join("hidden");
    fs::create_dir(&hidden).unwrap();
    store::set_excluded(&db, &hidden, true).unwrap();
    fs::write(hidden.join("b.png"), b"secret").unwrap();
    // The observer picks up changes to the exclusion policy before the
    // five-minute timer. No CLI rescan or restart should be needed.
    wait_for(|| f.status()["completed"].as_u64().unwrap() >= 2);
    assert!(f.status()["changes"].as_u64().unwrap() > 0);
    assert_eq!(store::present_items(&db).unwrap().len(), 1);
    assert_eq!(store::private_elsewhere(&db, &[]).unwrap(), [private.canonicalize().unwrap()]);
    let lock = db.immediate().unwrap();
    fs::write(root.join("b.jpg"), b"b").unwrap();
    let writes = server.logs().matches("writing scan").count();
    f.ok(&["source", "rescan"]);
    wait_for(|| server.logs().matches("writing scan").count() > writes);
    server.child.kill().unwrap();
    server.child.wait().unwrap();
    lock.commit().unwrap();
    let mut restarted = f.start();
    wait_for(|| store::present_items(&db).unwrap().len() == 2);
    store::forget_private_sources(&db).unwrap();
    assert!(store::empty_log(&db).unwrap());
    assert_eq!(fs::metadata(f.dir.path().join("library.db-wal")).unwrap().len(), 0);
    restarted.stop("-TERM");
    assert_eq!(store::ratings(&store::open_read_only(&f.database).unwrap()).unwrap()[&id], 4);
}
