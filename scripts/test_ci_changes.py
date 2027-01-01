"""Offline fixtures for ci_changes.py. No compiler, registry or Git history needed."""

from contextlib import chdir
import json
import os
from pathlib import Path
import subprocess
import tempfile
import unittest
from unittest.mock import patch

import ci_changes as ci


class WorkspaceTests(unittest.TestCase):
    def test_desktop_build_and_entry_points(self):
        root = Path(__file__).resolve().parents[1]
        # Guard the default-members glob used by the desktop build jobs.
        metadata = json.loads(subprocess.check_output(
            ["cargo", "metadata", "--offline", "--locked", "--no-deps", "--format-version", "1"],
            cwd=root,
        ))
        defaults = set(metadata["workspace_default_members"])
        names = {p["name"] for p in metadata["packages"] if p["id"] in defaults}
        self.assertEqual(names, {"rosier", "rosier-media"})

        graph = ci.Graph(root, resolve=False)
        self.assertEqual(graph.jobs("crates/rosier-api/src/lib.rs"), {"api", "server", "web", "android"})
        self.assertEqual(graph.jobs("crates/rosier/src/main.rs"), ci.DESKTOP)
        self.assertEqual(graph.jobs("crates/rosier-server/src/main.rs"), {"server"})
        self.assertEqual(graph.jobs("crates/rosier-web/src/lib.rs"), {"web"})
        self.assertEqual(graph.jobs("crates/rosier-android/src/lib.rs"), {"android"})
        self.assertEqual(graph.jobs("crates/rosier-ui/src/lib.rs"), ci.CLIENTS)


class ChangeTests(unittest.TestCase):
    # Git trees exercise the same diff and snapshot paths as real commits.
    def setUp(self):
        temp = Path(self.enterContext(tempfile.TemporaryDirectory()))
        repo = temp / "repo"
        repo.mkdir()
        self.enterContext(chdir(repo))
        self.enterContext(patch.dict(os.environ, CARGO_HOME=str(temp / "cargo"), RUSTUP_AUTO_INSTALL="0"))
        self.run_command("git", "init", "-q")
        self.write("Cargo.toml", """[workspace]
members = ["crates/*"]
resolver = "2"
[workspace.package]
version = "1.0.0"
[workspace.dependencies]
rosier-media = { path = "crates/rosier-media", version = "=1.0.0" }
rosier-core = { path = "crates/rosier-core", version = "=1.0.0" }
rosier-store = { path = "crates/rosier-store", version = "=1.0.0" }
""")
        self.member("rosier-media")
        self.member("rosier-core")
        self.member("rosier-store", 'rosier-media.workspace = true')
        self.member("rosier", 'db = { package = "rosier-store", path = "../rosier-store" }')
        self.member("rosier-server", 'rosier-store = { path = "../rosier-store" }')
        self.member("rosier-ui")
        self.member("rosier-web", 'rosier-ui = { path = "../rosier-ui", optional = true }')
        self.member("rosier-android", """[target.'cfg(target_os = "android")'.dependencies]
rosier-ui = { path = "../rosier-ui" }""")
        self.base = self.tree(lock=True)

    def run_command(self, *args):
        return subprocess.check_output(args, text=True).strip()

    def write(self, path, content):
        path = Path(path)
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(content)

    def member(self, name, dependencies=""):
        version = "version.workspace = true" if name in ("rosier", "rosier-media", "rosier-core", "rosier-store") else 'version = "1.0.0"'
        self.write(f"crates/{name}/Cargo.toml", f"""[package]
name = "{name}"
{version}
[dependencies]
{dependencies}
""")
        self.write(f"crates/{name}/src/lib.rs", "")

    def tree(self, lock=False):
        if lock:
            self.run_command("cargo", "generate-lockfile", "--offline", "--quiet")
        self.run_command("git", "add", "-A")
        return self.run_command("git", "write-tree")

    def test_products_and_reverse_dependencies(self):
        for name, expected in [
            ("rosier", {"rust", "screens"}),
            ("rosier-server", {"server"}),
            ("rosier-store", {"rust", "screens", "server"}),
            ("rosier-media", {"rust", "screens", "server"}),
            ("rosier-web", {"web"}),
            ("rosier-android", {"android"}),
            ("rosier-ui", {"web", "android"}),
        ]:
            with self.subTest(name=name):
                path = Path(f"crates/{name}/src/lib.rs")
                path.write_text("// changed")
                self.assertEqual(ci.classify(self.base, self.tree()), expected)
                path.write_text("")

    def test_non_cargo_inputs(self):
        for path, expected in [
            ("docs/decision.md", set()),
            ("README.md", set()),
            ("docs/privacy/index.html", {"rust"}),
            ("docs/api/v1/openapi.json", ci.CONTRACT),
            ("docs/api/v1/examples/media.json", ci.CONTRACT),
            ("docs/example.rs", ci.ALL),
            ("tests/screens/__screens__/linux-x11/a.png", {"screens"}),
            ("tests/screens/player.kago.yaml", {"screens"}),
            ("scripts/screens/pick-specs.sh", {"screens"}),
            ("scripts/screens/hosts.sh", ci.CLIENTS),
            ("tests/screens/web/search.kago.yaml", {"web"}),
            ("tests/screens/web/__screens__/wide/grid.png", {"web"}),
            ("tests/screens/android/display.kago-vars.yaml", {"android"}),
            ("tests/screens/android/__screens__/phone/grid.png", {"android"}),
            ("scripts/android/emulator.sh", {"android"}),
            ("android/driver/src/main/java/Keyboard.java", {"android"}),
            (".github/workflows/screens-host.yml", ci.CLIENTS),
            (".github/workflows/screens.yml", {"screens", "web", "android"}),
            (".github/workflows/screens-run.yml", {"screens"}),
            (".github/workflows/rust.yml", {"rust", "api", "server", "web", "android"}),
            ("tests/fixtures/a.jpg", ci.DESKTOP),
            ("tests/fixtures/contract/request.json", ci.CONTRACT),
            ("packaging/linux/rosier-server.service", {"server"}),
            ("packaging/windows/fetch-libmpv.sh", ci.DESKTOP),
            ("assets/logo.svg", ci.DESKTOP | ci.CLIENTS),
            ("translations/ja.ftl", ci.DESKTOP | ci.CLIENTS),
            ("gradle/wrapper/gradle-wrapper.properties", {"android"}),
            ("android/gradle/wrapper/gradle-wrapper.properties", {"android"}),
            ("android/app/src/main/AndroidManifest.xml", {"android"}),
            ("android/app/build.gradle.kts", {"android"}),
            ("web/index.html", {"web"}),
            ("scripts/web/check.py", {"web"}),
            ("scripts/build-server.sh", {"server"}),
            ("scripts/build-web.sh", {"web"}),
            ("scripts/build-android.sh", {"android"}),
            ("scripts/check-api.sh", {"api"}),
            ("scripts/api_compat.py", {"api"}),
            (".spectral.yaml", {"api"}),
            ("scripts/spectral/package.json", {"api"}),
            ("scripts/spectral/package-lock.json", {"api"}),
            ("scripts/check-targets.sh", ci.ALL),
            ("scripts/ci_changes.py", ci.ALL),
            ("scripts/test_ci_changes.py", ci.ALL),
            (".github/workflows/changes.yml", ci.ALL),
            ("something/unknown", ci.ALL),
        ]:
            with self.subTest(path=path):
                self.write(path, "new")
                self.assertEqual(ci.classify(self.base, self.tree()), expected)
                Path(path).unlink()

    def test_rename_across_hosts(self):
        self.write("web/index.html", "host")
        before = self.tree()
        Path("web").rename("android")
        self.assertEqual(ci.classify(before, self.tree()), ci.CLIENTS)

    def test_api_examples_are_checked_even_when_removed(self):
        self.write("docs/api/v1/examples/marks.json", "[]")
        jobs = ci.outputs(ci.classify(self.tree(), self.base))
        self.assertTrue(jobs["api"] and not jobs["docs-only"] and not jobs["desktop"])

    def test_docs_and_mixed_changes(self):
        self.write("docs/guide.md", "guide")
        self.assertTrue(ci.outputs(ci.classify(self.base, self.tree()))["docs-only"])
        self.write("crates/rosier/locales/ja.ftl", "title")
        self.assertEqual(ci.classify(self.base, self.tree()), ci.DESKTOP)
        self.write("crates/rosier-server/src/handlers.rs", "handler")
        self.assertEqual(ci.classify(self.base, self.tree()), ci.ALL)

    def test_client_visible_server_changes(self):
        self.write("crates/rosier-server/src/handlers.rs", "handler")
        self.assertEqual(ci.classify(self.base, self.tree()), ci.CONTRACT)
        self.member("rosier-api")
        self.member("rosier-server-handlers")
        base = self.tree(lock=True)
        for name in ("rosier-api", "rosier-server-handlers"):
            path = Path(f"crates/{name}/src/lib.rs")
            path.write_text("// changed")
            self.assertEqual(ci.classify(base, self.tree()), ci.CONTRACT)
            path.write_text("")

    def test_rename_across_owners(self):
        self.write("crates/rosier/src/old\nfile.rs", "// content")
        base = self.tree()
        Path("crates/rosier/src/old\nfile.rs").rename("crates/rosier-server/src/new.rs")
        self.assertEqual(ci.classify(base, self.tree()), {"rust", "screens", "server"})

    def test_deletion(self):
        self.write("crates/rosier-server/src/removed.rs", "// content")
        self.assertEqual(ci.classify(self.tree(), self.base), {"server"})

    def test_new_unknown_crate(self):
        self.member("rosier-unknown")
        self.assertEqual(ci.classify(self.base, self.tree(lock=True)), ci.ALL)

    def test_release_version(self):
        manifest = Path("Cargo.toml")
        manifest.write_text(manifest.read_text().replace("1.0.0", "1.1.0"))
        head = self.tree(lock=True)
        self.assertTrue(ci.outputs(ci.classify(self.base, head))["version-only"])
        self.assertEqual(ci.classify(self.base, head, push=True), ci.DESKTOP)
        self.write("crates/rosier/src/lib.rs", "// also code")
        jobs = ci.outputs(ci.classify(self.base, self.tree()))
        self.assertTrue(jobs["rust"] and jobs["screens"] and not jobs["version-only"])

    def test_lock_only_dependency_bump(self):
        # Supply two versions from a local Cargo directory source, no downloads.
        home = Path(os.environ["CARGO_HOME"])
        vendor = home / "vendor"
        self.write(home / "config.toml", f"""[source.crates-io]
replace-with = "fixture"
[source.fixture]
directory = "{vendor}"
""")
        self.member("rosier-server", 'fixture = "1"')
        for version in ["1.0.0", "1.0.1"]:
            package = vendor / version
            self.write(package / "Cargo.toml", f'[package]\nname = "fixture"\nversion = "{version}"\n')
            self.write(package / "src/lib.rs", "")
            self.write(package / ".cargo-checksum.json", '{"package":null,"files":{}}')
            if version == "1.0.0":
                base = self.tree(lock=True)
        head = self.tree(lock=True)
        self.assertEqual(ci.changed_paths(base, head), [("M", "Cargo.lock")])
        self.assertEqual(ci.classify(base, head), {"server"})

    def test_root_dependency_and_global_settings(self):
        self.write("crates/rosier-ui/Cargo.toml", Path("crates/rosier-ui/Cargo.toml").read_text()
                   + "\n[features]\nextra = []\n")
        self.member("rosier-web", "rosier-ui.workspace = true")
        manifest = Path("Cargo.toml")
        manifest.write_text(manifest.read_text() + 'rosier-ui = { path = "crates/rosier-ui" }\n')
        base = self.tree(lock=True)
        manifest.write_text(manifest.read_text().replace('rosier-ui" }', 'rosier-ui", features = ["extra"] }'))
        self.assertEqual(ci.classify(base, self.tree()), {"web"})
        manifest.write_text(manifest.read_text() + "\n[profile.release]\nlto = true\n")
        self.assertEqual(ci.classify(base, self.tree()), ci.ALL)

    def test_inconsistent_lock_is_not_a_release(self):
        lock = Path("Cargo.lock")
        lock.write_text(lock.read_text().replace('version = "1.0.0"', 'version = "1.0.1"', 1))
        self.assertEqual(ci.classify(self.base, self.tree()), ci.ALL)

    def test_truncated_or_oversized_diff(self):
        for data in (b"M\0README.md", b"A\0docs/page.md\0" * 3000):
            with patch.object(subprocess, "check_output", return_value=data):
                self.assertEqual(ci.classify("base", "head"), ci.ALL)
