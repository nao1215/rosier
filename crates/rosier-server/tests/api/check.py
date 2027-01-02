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
        self.args = [SERVER, "--database", self.db, "--config", self.config]
        self.cli("init")
        self.provision()

    def cli(self, *args, data="", success=True):
        result = subprocess.run(self.args + list(args), text=True, capture_output=True,
                                input=data, timeout=15)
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
            self.server = subprocess.Popen(self.args + ["serve", "--bind", "127.0.0.1:0"], stderr=log)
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

    def runn(self, name, **env):
        args = ["runn", "run"]
        if name != "probes":
            args.extend(["--http-openapi3", f"service:{ROOT}/docs/api/v1/openapi.json"])
        subprocess.run([*args, HERE / f"{name}.yml"], check=True, timeout=30,
                       env=dict(os.environ, ROSIER_TEST_URL=f"http://{self.address}",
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


if __name__ == "__main__":
    unittest.main()
