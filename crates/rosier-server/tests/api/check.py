"""Run against a throwaway library and the release binary. Requires runn 1.12."""
import base64
import hashlib
import hmac
import http.client
import json
import os
from pathlib import Path
import sqlite3
import struct
import subprocess
import tempfile
import time
import unittest

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]
SERVER = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")) / "release/rosier-server"
PASSWORD = "test only owner password"


def totp(secret):
    key = base64.b32decode(secret)
    counter = struct.pack(">Q", int(time.time()) // 30)
    value = hmac.digest(key, counter, hashlib.sha1)
    i = value[-1] & 15
    return f"{(int.from_bytes(value[i:i + 4], 'big') & 0x7fffffff) % 1000000:06d}"


class Service(unittest.TestCase):
    def setUp(self):
        work = tempfile.TemporaryDirectory()
        self.addCleanup(work.cleanup)
        self.work = Path(work.name)
        self.db = self.work / "library.db"
        self.config = self.work / "config.json"
        self.log = self.work / "log"
        self.env = os.environ.copy()
        self.args = [SERVER, "--database", self.db, "--config", self.config]
        self.cli("init")
        self.provision()

    def cli(self, *args, data="", success=True):
        result = subprocess.run(self.args + list(args), text=True, capture_output=True,
                                input=data, timeout=15, env=self.env)
        self.assertEqual(result.returncode == 0, success, result.stderr)
        return result.stdout

    def provision(self, command="provision", password=PASSWORD, **kwargs):
        self.cli("owner", command, data=f"{password}\n{password}\n", **kwargs)

    def enroll(self):
        with subprocess.Popen(self.args + ["owner", "enroll"], text=True, stdin=subprocess.PIPE,
                              stdout=subprocess.PIPE) as process:
            secret = process.stdout.readline().split()[-1]
            out, _ = process.communicate(totp(secret) + "\n", timeout=10)
        self.assertEqual(process.returncode, 0)
        codes = [line.split()[-1] for line in out.splitlines()]
        self.assertEqual(len(set(codes)), 8)
        return secret, codes

    def start(self):
        with self.log.open("a") as log:
            self.server = subprocess.Popen(self.args + ["serve", "--bind", "127.0.0.1:0"],
                                           stderr=log, env=self.env)
        self.addCleanup(self.stop)
        for _ in range(400):
            self.assertIsNone(self.server.poll(), self.log.read_text())
            status = self.work / "library.db.server-status.json"
            if status.exists():
                data = json.loads(status.read_text())
                if data["pid"] == self.server.pid and data["listen"]:
                    self.address = data["listen"]
                    return
            time.sleep(.025)
        self.fail("server did not start")

    def stop(self):
        if self.server.poll() is None:
            self.server.terminate()
            self.assertEqual(self.server.wait(10), 0)

    def runn(self, name, url=None, **env):
        args = ["runn", "run"]
        if name != "probes":
            args.extend(["--http-openapi3", f"service:{ROOT}/docs/api/v1/openapi.json"])
        subprocess.run([*args, HERE / f"{name}.yml"], check=True, timeout=30,
                       env=dict(os.environ, ROSIER_TEST_URL=url or f"http://{self.address}",
                                ROSIER_TEST_PASSWORD=PASSWORD, **env))

    def connection(self):
        return http.client.HTTPConnection(self.address, timeout=8)

    def request(self, method, path, status, token=None, body=None, **headers):
        conn = self.connection()
        if token:
            headers["Authorization"] = "Bearer " + token
        if body is not None:
            headers["Content-Type"] = "application/json"
            body = json.dumps(body)
        try:
            conn.request(method, "/api/v1" + path, body, headers)
            res = conn.getresponse()
            self.headers = res.headers
            raw = res.read()
            self.assertEqual(res.status, status, raw)
            self.assertEqual(res.headers["Cache-Control"], "private, no-store")
            return json.loads(raw) if raw else None
        finally:
            conn.close()

    def login(self, status=201, password=PASSWORD, **fields):
        return self.request("POST", "/sessions/native", status,
                            body=dict(password=password, device_name="Phone", **fields))

    def current(self, session, status=200):
        return self.request("GET", "/sessions/current", status, session["access_token"])


class Authentication(Service):
    def test_contract(self):
        self.start()
        self.runn("probes")
        self.runn("sessions")

    @unittest.skipUnless(os.name == "posix", "terminal echo check requires a PTY")
    def test_recovery_does_not_echo_password(self):
        import pty
        import select
        import termios

        pid, terminal = pty.fork()
        if pid == 0:
            os.execv(SERVER, self.args + ["owner", "recover"])
        output = b""
        try:
            for prompt in (b"New password: ", b"Confirm password: "):
                deadline = time.monotonic() + 5
                while prompt not in output:
                    self.assertTrue(select.select([terminal], [], [], max(0, deadline - time.monotonic()))[0])
                    output += os.read(terminal, 1024)
                while termios.tcgetattr(terminal)[3] & termios.ECHO:
                    self.assertLess(time.monotonic(), deadline)
                    time.sleep(.01)
                os.write(terminal, PASSWORD.encode() + b"\n")
            while select.select([terminal], [], [], 5)[0]:
                try:
                    data = os.read(terminal, 1024)
                except OSError:
                    break
                if not data:
                    break
                output += data
        finally:
            os.close(terminal)
            _, status = os.waitpid(pid, 0)
        self.assertEqual(status, 0)
        self.assertNotIn(PASSWORD.encode(), output)

    def test_local_bootstrap_limits_and_redaction(self):
        self.provision(success=False)
        self.provision("recover", "short", success=False)
        keys = self.work / "library.db.owner.json"
        self.assertEqual(keys.stat().st_mode & 0o777, 0o600)
        keys.chmod(0o644)
        self.cli("serve", success=False)
        keys.chmod(0o600)
        self.start()
        self.request("POST", "/sessions", 401, body={}, Origin="https://example.org")
        self.request("POST", "/sessions/native", 400, body={"data": "x" * 9000})
        session = self.login()
        for _ in range(4):
            self.login(401, "wrong-password")
        self.login(429)
        self.assertIn("Retry-After", self.headers)
        with sqlite3.connect(self.db) as db:
            events = [r[0] for r in db.execute("SELECT event FROM server_audit")]
            self.assertEqual(events.count("denied"), 4)
            self.assertIn("login", events)
            rows = "\n".join(db.iterdump())
        self.stop()
        for secret in [PASSWORD, "wrong-password", session["access_token"], session["renewal_token"]]:
            self.assertNotIn(secret, self.log.read_text() + rows)
        self.assertNotIn("Phone", self.log.read_text())

    def test_second_factor_replay_and_reset(self):
        secret, codes = self.enroll()
        self.start()
        invalid = self.login(401)
        code = totp(secret)
        first = self.login(factor=code)
        self.assertEqual(invalid, self.login(401, factor=code))
        second = self.login(factor=codes[0])
        self.assertEqual(invalid, self.login(401, factor=codes[0]))
        with sqlite3.connect(self.db) as db:
            stored = "\n".join(db.iterdump()) + self.log.read_text()
            for value in [secret, *codes]:
                self.assertNotIn(value, stored)
        self.cli("owner", "reset-mfa")
        self.current(first, 401)
        self.current(second, 401)

    def test_device_revocation_and_password_recovery(self):
        self.start()
        a, b = self.login(), self.login()
        self.assertIn(a["session_id"], self.cli("owner", "devices"))
        self.request("DELETE", "/sessions/" + a["session_id"], 204, b["access_token"])
        self.current(a, 401)
        self.request("POST", "/sessions/renew", 401, a["renewal_token"])
        self.current(b)
        self.cli("owner", "revoke", b["session_id"])
        self.current(b, 401)
        c = self.login()
        self.provision("recover", PASSWORD + "2")
        self.current(c, 401)
        self.login(401)
        d = self.login(password=PASSWORD + "2")
        self.request("DELETE", "/sessions", 204, d["access_token"])
        self.current(d, 401)

    def test_backup_cannot_restore_a_session(self):
        self.start()
        session = self.login()
        with sqlite3.connect(self.db) as db, sqlite3.connect(self.work / "copy") as backup:
            db.backup(backup)
            self.assertEqual(backup.execute("SELECT count(*) FROM server_session").fetchone()[0], 1)
            self.cli("owner", "revoke-all")
            self.current(session, 401)
            self.stop()
            backup.backup(db)
        self.start()
        self.current(session, 401)
        self.request("POST", "/sessions/renew", 401, session["renewal_token"])
        self.current(self.login())


class Authorization(Service):
    def setUp(self):
        super().setUp()
        self.root = self.work / "shared"
        self.root.mkdir()
        self.photo = self.root / "visible.jpg"
        self.photo.write_bytes(b"image")
        self.cli("source", "share", self.root)
        self.cli("source", "rescan")
        self.start()
        self.access = self.login()["access_token"]
        self.wait_scan(1)
        self.item, = self.items()
        self.path = "/items/" + self.item["id"]

    def wait_scan(self, n):
        for _ in range(300):
            if json.loads((self.work / "library.db.server-status.json").read_text())["completed"] >= n:
                return
            time.sleep(.025)
        self.fail("no successful scan")

    def get(self, path, status=200, **headers):
        return self.request("GET", path, status, self.access, **headers)

    def items(self):
        return self.get("/library")["items"]

    def unavailable(self):
        self.assertEqual(self.items(), [])
        self.assertEqual(self.get("/search?q=visible")["items"], [])
        headers = {"If-None-Match": self.item["etag"], "Range": "bytes=0-2"}
        self.assertEqual(self.get(self.path, 404, **headers), self.get("/items/missing", 404, **headers))
        for method in ["HEAD", "GET"]:
            responses = []
            for path in [self.path, "/items/missing"]:
                body = self.request(method, path, 404, self.access, **headers)
                responses.append((body, {k: v for k, v in self.headers.items()
                                         if k.lower() not in ("date", "x-request-id")}))
                self.assertNotIn("ETag", self.headers)
            self.assertEqual(*responses)

    def test_contract_and_logout(self):
        self.runn("library", TEST_ACCESS=self.access)
        self.get(self.path, 304, **{"If-None-Match": self.item["etag"]})
        self.request("HEAD", self.path, 200, self.access)
        self.assertEqual(self.headers["ETag"], self.item["etag"])
        self.request("DELETE", "/sessions/current", 204, self.access)
        for path in ("/library", "/search?q=visible", self.path):
            self.get(path, 401, **{"If-None-Match": self.item["etag"], "Range": "bytes=0-2"})

    def test_external_private_hidden_nested_and_excluded_rows(self):
        for name in ["nested", "excluded", "individual"]:
            folder = self.root / name
            folder.mkdir()
            (folder / f"secret-{name}.jpg").write_bytes(b"media")
        self.cli("source", "rescan")
        self.wait_scan(2)
        self.assertEqual(len(self.items()), 4)
        with sqlite3.connect(self.db) as db:
            for ident, name, private in [(2, "unshared", 0), (3, "private", 1), (4, "nested", 0)]:
                folder = self.root / name if name == "nested" else self.work / name
                folder.mkdir(exist_ok=True)
                db.execute("INSERT INTO source(id,path,added,private) VALUES(?,?,0,?)",
                           (ident, bytes(folder), private))
                if name != "nested":
                    path = folder / f"secret-{name}.jpg"
                    path.write_bytes(b"media")
                    db.execute("INSERT INTO item(source_id,path,kind,size,mtime) VALUES(?,?,0,5,0)",
                               (ident, bytes(path)))
            db.execute("INSERT INTO excluded VALUES(?)", (bytes(self.root / "excluded"),))
            db.execute("INSERT INTO hidden_item SELECT id FROM item WHERE path=?",
                       (bytes(self.root / "individual/secret-individual.jpg"),))
            db.execute("INSERT INTO tag VALUES('secret-tag',1), ('sunrise',0)")
            db.execute("INSERT INTO item_tag SELECT id,name FROM item CROSS JOIN tag WHERE path=?",
                       (bytes(self.photo),))
        self.assertEqual([i["title"] for i in self.items()], ["visible.jpg"])
        self.assertEqual(self.get(self.path)["tags"], ["sunrise"])
        self.assertEqual(self.get("/search?q=SUNRISE")["items"], self.items())
        self.assertEqual(self.get("/search?q=secret"), {"items": []})
        self.assertNotIn(str(self.work), json.dumps(self.items()))
        self.assertNotIn("secret", self.log.read_text())
        with sqlite3.connect(self.db) as db:
            db.execute("UPDATE source SET private=1 WHERE id=1")
        self.unavailable()

    def test_administration_files_and_future_media_routes_are_unavailable(self):
        self.stop()
        # The extension alone cannot make a configuration or backup into media.
        renamed = self.root / "settings.jpg"
        self.config.rename(renamed)
        self.config = self.args[-1] = renamed
        (self.root / "rosier-before-v3-test.jpg").write_bytes(b"backup")
        (self.root / "db.jpg").symlink_to(self.db)
        self.start()
        self.wait_scan(1)
        self.access = self.login()["access_token"]
        self.assertEqual([i["title"] for i in self.items()], ["visible.jpg"])
        for suffix in ["/thumbnail", "/pages/0", "/video"]:
            for path in (self.path, "/items/missing"):
                self.assertIsNone(self.get(path + suffix, 404, Range="bytes=0-1"))
                self.assertNotIn("ETag", self.headers)
                self.assertNotIn("Content-Range", self.headers)

    def test_hidden_and_stale_cursor(self):
        (self.root / "z.jpg").write_bytes(b"z")
        self.cli("source", "rescan")
        self.wait_scan(2)
        first = self.get("/library?limit=1")
        path = "/library?limit=1&cursor=" + first["next_cursor"]
        self.assertEqual(self.get(path)["items"][0]["title"], "z.jpg")
        self.get(path.replace("limit=1", "limit=2"), 409)
        self.request("GET", path, 409, self.login()["access_token"])
        self.get("/library?limit=101", 400)
        self.get("/search?q=" + "x" * 257, 400)
        with sqlite3.connect(self.db) as db:
            db.execute("INSERT INTO hidden_item SELECT id FROM item")
        self.get(path, 409)
        self.unavailable()

    def test_replacement_even_with_same_stamp_and_aliases(self):
        stamp = self.photo.stat().st_mtime_ns
        self.photo.rename(self.work / "original")
        self.photo.write_bytes(b"other")
        os.utime(self.photo, ns=(stamp, stamp))
        self.unavailable()
        self.cli("source", "rescan")
        self.wait_scan(2)
        self.assertNotEqual(self.items()[0]["id"], self.item["id"])
        self.get(self.path, 404)
        self.photo.unlink()
        self.photo.symlink_to(self.db)
        self.unavailable()
        self.photo.unlink()
        self.photo.hardlink_to(self.config)
        self.unavailable()

    def test_unshare_and_new_root_at_same_path(self):
        self.root.rename(self.work / "old")
        self.root.mkdir()
        self.photo.write_bytes(b"other")
        self.unavailable()
        self.cli("source", "unshare", "1")
        self.unavailable()
        with sqlite3.connect(self.db) as db:
            db.execute("PRAGMA foreign_keys=ON")
            db.execute("DELETE FROM source")
        self.assertIn("shared=2", self.cli("source", "share", self.root))
        self.wait_scan(2)
        self.assertNotEqual(self.items()[0]["source_id"], self.item["source_id"])
        self.get(self.path, 404)
        self.cli("source", "unshare", "2")
        self.unavailable()


if __name__ == "__main__":
    unittest.main()
