"""Exercise both local entry points against the store's generated fixtures.

Build rosier and rosier-server in release mode first. No display is needed.
"""

from concurrent.futures import ThreadPoolExecutor
from contextlib import closing
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[1]
BIN = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")).resolve() / "release"
SCHEMA = ROOT / "crates/rosier-store/src/schema"


class SharedLibrary(unittest.TestCase):
    def setUp(self):
        self.home = Path(self.enterContext(tempfile.TemporaryDirectory())).resolve()
        self.path = self.home / "rosier.db"

    def desktop(self, *args):
        env = dict(os.environ, HOME=str(self.home), XDG_CACHE_HOME=str(self.home / "cache"),
                   XDG_DATA_HOME=str(self.home / "data"), ROSIER_DB=str(self.path))
        return subprocess.check_output([BIN / "rosier", *args], env=env, text=True, stderr=subprocess.PIPE)

    def server(self, command):
        out = subprocess.check_output([BIN / "rosier-server", command, self.path], text=True, stderr=subprocess.PIPE)
        return dict(line.split("=", 1) for line in out.splitlines())

    def compare_readers(self, books):
        desktop = json.loads(self.desktop("info", "--json"))
        server = self.server("info")
        self.assertEqual(desktop["resolved_database"], str(self.path))
        self.assertEqual(server["resolved_database"], desktop["resolved_database"])
        self.assertEqual(server["library_id"], desktop.get("library_id", "unassigned"))
        for key in ("books", "favorites", "ratings", "tags"):
            self.assertEqual(desktop[key], books)
            self.assertEqual(server[key], str(books))
        return desktop.get("library_id")

    def test_only_the_server_requires_explicit_creation(self):
        self.path = self.home / "chosen" / "my library.db"
        for command in ("info", "migrate"):
            with self.assertRaises(subprocess.CalledProcessError):
                self.server(command)
            self.assertFalse(self.path.parent.exists())
        self.desktop("add", self.home)
        self.assertIsNotNone(self.compare_readers(0))
        self.assertEqual(list(self.home.rglob("*.db")), [self.path])

    def test_either_entry_point_refuses_a_future_library(self):
        self.desktop("init")
        with closing(sqlite3.connect(self.path)) as db:
            db.execute("UPDATE library SET version = 999")
            db.commit()
        before = self.path.read_bytes()
        for call, command in ((self.desktop, "info"), (self.server, "info"),
                              (self.desktop, "scan"), (self.server, "migrate")):
            with self.assertRaises(subprocess.CalledProcessError):
                call(command)
            self.assertEqual(self.path.read_bytes(), before)
            self.assertFalse(list(self.home.glob("*.bak")))

    def test_fresh_and_current(self):
        for owner in ("desktop", "server"):
            self.path = self.home / f"{owner}.db"
            getattr(self, owner)("init")
            identity = self.compare_readers(0)
            self.assertIsNotNone(identity)
            self.server("migrate")
            self.desktop("scan")
            self.assertEqual(self.compare_readers(0), identity)
        self.assertEqual(list(self.home.glob("*.bak")), [])

    def rows(self):
        with closing(sqlite3.connect(self.path.as_uri() + "?mode=ro", uri=True)) as db:
            return [db.execute(f"SELECT * FROM {table}").fetchall() for table in (
                "item", "playlist", "playlist_item", "rating", "hidden_item", "tag",
                "item_tag", "watch", "bookmark", "board", "board_item")]

    def previous(self):
        with closing(sqlite3.connect(self.path)) as db:
            db.execute("PRAGMA journal_mode=WAL")
            for file in ("v0.27.0.sql", "sample.sql"):
                db.executescript((SCHEMA / file).read_text())

    @unittest.skipUnless(os.name == "posix" and os.geteuid() != 0, "needs Unix file permissions")
    def test_inaccessible_library_is_never_replaced(self):
        self.previous()
        before = self.path.read_bytes()
        self.path.chmod(0)
        try:
            with self.assertRaises(subprocess.CalledProcessError):
                self.desktop("add", self.home)
            with self.assertRaises(subprocess.CalledProcessError):
                self.server("migrate")
        finally:
            self.path.chmod(0o600)
        self.assertEqual(self.path.read_bytes(), before)
        self.assertEqual(list(self.home.rglob("*.db")), [self.path])
        self.assertEqual(list(self.home.glob("*.bak")), [])

    def test_two_processes_perform_one_upgrade(self):
        self.previous()
        before = self.rows()
        with ThreadPoolExecutor(max_workers=2) as pool:
            server = pool.submit(self.server, "migrate")
            desktop = pool.submit(self.desktop, "add", self.home)
            desktop.result()
            self.assertEqual(server.result()["library_id"], self.compare_readers(1))
        self.assertEqual(self.rows(), before)
        self.assertEqual(len(list(self.home.glob("*.bak"))), 1)

    def test_either_writer_can_upgrade_the_release(self):
        for owner in ("desktop", "server"):
            self.path = self.home / f"{owner}.db"
            self.previous()
            before = self.rows()
            self.assertIsNone(self.compare_readers(1))
            if owner == "server":
                self.server("migrate")
            else:
                self.desktop("add", self.home)
            identity = self.compare_readers(1)
            self.assertIsNotNone(identity)
            self.assertEqual(self.server("migrate")["library_id"], identity)
            self.assertEqual(self.rows(), before)
        self.assertEqual(len(list(self.home.glob("*.bak"))), 2)


if __name__ == "__main__":
    unittest.main()
