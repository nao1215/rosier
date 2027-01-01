"""Select CI jobs from two Git revisions. With no revisions, select everything."""

import argparse
from collections import defaultdict
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile
import tomllib


# Desktop has two independently selectable workflows. Web and Android include
# their server fixtures. No iOS runner until the host exists.
DESKTOP = {"rust", "screens"}
CLIENTS = {"web", "android"}
CONTRACT = CLIENTS | {"api", "server"}
ALL = DESKTOP | CONTRACT
PRODUCTS = {
    "rosier": DESKTOP,
    "rosier-desktop": DESKTOP,
    "rosier-server": {"server"},
    "rosier-web": {"web"},
    "rosier-android": {"android"},
}
LIBRARIES = {
    "rosier-api", "rosier-client", "rosier-core", "rosier-media",
    "rosier-server-handlers", "rosier-store", "rosier-ui",
}
ROOTS = {"Cargo.toml", "Cargo.lock"}


def changed_paths(base, head):
    # No rename heuristics or patch limits. A move is a deletion and an
    # addition, even for binary files and names containing tabs or newlines.
    data = subprocess.check_output(
        ["git", "diff", "--no-renames", "--name-status", "-z", base, head, "--"]
    ).decode()
    fields = data.split("\0")
    if fields.pop() or not fields or len(fields) % 2 or len(fields) >= 2 * 3000:
        raise ValueError("empty, incomplete or oversized diff")
    changes = list(zip(fields[::2], fields[1::2]))
    if any(status not in {"A", "M", "D"} or not path for status, path in changes):
        raise ValueError("unexpected diff record")
    return changes


def snapshot(revision, directory):
    # Archive the subtree itself. With a path filter on the root tree Git
    # still tries to fetch unrelated blobs missing from a sparse checkout.
    directory.mkdir()
    for name in ROOTS:
        (directory / name).write_bytes(subprocess.check_output(["git", "show", f"{revision}:{name}"]))
    data = subprocess.check_output(["git", "archive", f"{revision}:crates"])
    with tarfile.open(fileobj=io.BytesIO(data)) as archive:
        archive.extractall(directory / "crates", filter="data")


def read_toml(path):
    with path.open("rb") as file:
        return tomllib.load(file)


def release_inputs(root):
    """Remove only a consistent release version from the published crates."""
    manifest = read_toml(root / "Cargo.toml")
    lock = read_toml(root / "Cargo.lock")
    workspace = manifest["workspace"]
    version = workspace["package"].pop("version")
    libraries = ["rosier-media", "rosier-core", "rosier-store"]
    for name in libraries:
        dependency = workspace["dependencies"][name]
        if dependency["path"] != f"crates/{name}" or dependency.pop("version") != "=" + version:
            raise ValueError(f"inconsistent {name} version")
    for name in ["rosier", *libraries]:
        package, = (p for p in lock["package"] if p["name"] == name and "source" not in p)
        if package.pop("version") != version:
            raise ValueError("inconsistent workspace version")
    return version, (manifest, lock)


def version_only(old, new):
    # Compare the entire parsed files, including every registry checksum.
    # A version line in another package is never enough to skip the checks.
    try:
        old_version, left = release_inputs(old)
        new_version, right = release_inputs(new)
        return old_version != new_version and left == right
    except (KeyError, ValueError):
        return False


class Graph:
    def __init__(self, root, resolve):
        # For path changes Cargo knows all workspace edges (even optional,
        # renamed and platform-specific ones) without a warm registry cache.
        option = "--all-features" if resolve else "--no-deps"
        metadata = json.loads(subprocess.check_output(
            ["cargo", "metadata", "--offline", "--locked", "--format-version", "1", option],
            cwd=root, env={**os.environ, "RUSTUP_AUTO_INSTALL": "0"},
        ))
        packages = {p["id"]: p for p in metadata["packages"]}
        members = {key: packages[key]["name"] for key in metadata["workspace_members"]}
        self.owners = {}
        for key, name in members.items():
            if name not in PRODUCTS and name not in LIBRARIES:
                raise ValueError("unknown workspace member")
            directory = Path(packages[key]["manifest_path"]).parent.relative_to(root)
            self.owners[directory] = name

        self.users = defaultdict(set)
        self.inputs = {}
        for key, name in members.items():
            dependencies = packages[key]["dependencies"]
            for dep in dependencies:
                if "path" in dep:
                    owner = self.owners[Path(dep["path"]).relative_to(root)]
                    self.users[owner].add(name)
            # Inherited requirements and feature requests can change even
            # when Cargo still resolves the same version.
            self.inputs[name] = [{k: v for k, v in d.items() if k != "path"} for d in dependencies]

        if resolve:
            self.resolved_inputs(metadata["resolve"]["nodes"], packages, members)

    def resolved_inputs(self, nodes, packages, members):
        # Registry and git IDs carry the version and source. Replace only
        # workspace IDs, whose absolute paths differ between snapshots.
        if {node["id"] for node in nodes} != packages.keys():
            raise ValueError("incomplete Cargo graph")
        for node in nodes:
            key = node["id"]
            owner = members.get(key, key)
            edges = []
            for dep in node["deps"]:
                child = members.get(dep["pkg"], dep["pkg"])
                self.users[child].add(owner)
                edges.append((child, dep["name"], dep["dep_kinds"]))
            self.inputs[owner] = (
                packages[key]["version"], node["features"], edges, self.inputs.get(owner)
            )

    def consumers(self, package):
        jobs = set()
        seen = set()
        pending = [package]
        while pending:
            name = pending.pop()
            if name in seen:
                continue
            seen.add(name)
            jobs.update(PRODUCTS.get(name, ()))
            if name in {"rosier-api", "rosier-server-handlers"}:
                jobs.update(CONTRACT)
            pending.extend(self.users[name])
        if not jobs:
            raise ValueError("no known consumer")
        return jobs

    def jobs(self, path):
        for parent in Path(path).parents:
            if parent in self.owners:
                name = self.owners[parent]
                relative = Path(path).relative_to(parent).as_posix()
                if name == "rosier-server" and relative.startswith(("src/handlers", "src/api", "src/routes")):
                    return CONTRACT
                return self.consumers(name)
        raise ValueError("no Cargo owner")


def resolved_changes(old, new):
    # Walking up from each changed input gives the union of affected product
    # closures, including consumers that existed only on the base revision.
    jobs = set()
    for key in old.inputs.keys() | new.inputs.keys():
        if old.inputs.get(key) != new.inputs.get(key):
            for graph in (old, new):
                if key in graph.inputs:
                    jobs.update(graph.consumers(key))
    if not jobs:
        raise ValueError("root change not explained by Cargo")
    return jobs


def cargo_jobs(base, head, changes, push):
    roots = {path for _, path in changes} & ROOTS
    with tempfile.TemporaryDirectory() as temp:
        old, new = Path(temp) / "base", Path(temp) / "head"
        snapshot(base, old)
        snapshot(head, new)
        release = roots == ROOTS and version_only(old, new)
        if "Cargo.toml" in roots and not release:
            before, after = read_toml(old / "Cargo.toml"), read_toml(new / "Cargo.toml")
            # Profiles, lints, resolver settings etc. affect every build.
            for manifest in (before, after):
                manifest["workspace"].pop("dependencies", None)
            if before != after:
                return ALL
        # A member manifest may add or remove edges without touching the
        # workspace manifest. Require a valid lock on both sides in that case.
        resolve = bool(roots and not release) or any(path.endswith("/Cargo.toml") for _, path in changes)
        left, right = Graph(old, resolve), Graph(new, resolve)
        jobs = resolved_changes(left, right) if roots and not release else set()
        if release:
            # Release Smoke builds the archives on the PR. Main tests them too.
            jobs.update(DESKTOP if push else {"version-only"})
        for status, path in changes:
            if path in ROOTS:
                continue
            if status != "A":
                jobs.update(left.jobs(path))
            if status != "D":
                jobs.update(right.jobs(path))
        return jobs


def other_jobs(path):
    if path.startswith("docs/api/"):
        return CONTRACT
    if path in {".spectral.yaml", "scripts/check-api.sh", "scripts/api_compat.py"} or path.startswith("scripts/spectral/"):
        return {"api"}
    if path.endswith(".rs") and not path.startswith("fuzz/"):
        return ALL  # Rust outside the known Cargo projects
    if path == "docs/privacy/index.html":  # included in a Rust test
        return {"rust"}
    if path.startswith("docs/") or path in {
        "README.md", "CHANGELOG.md", "CONTRIBUTING.md", "CODE_OF_CONDUCT.md", "SECURITY.md",
    }:
        return set()
    for target in CLIENTS:
        if path.startswith(f"tests/screens/{target}/"):
            return {target}
    if path in {"scripts/screens/hosts.sh", ".github/workflows/screens-host.yml"}:
        return CLIENTS
    if path == ".github/workflows/screens.yml":
        return {"screens"} | CLIENTS
    if (path.startswith(("tests/screens/__screens__/", "scripts/screens/"))
            or path == ".github/workflows/screens-run.yml"
            or (path.startswith("tests/screens/") and path.endswith((".kago.yaml", ".kago-vars.yaml")))):
        return {"screens"}
    if path == ".github/workflows/rust.yml":
        return {"rust"} | CONTRACT
    if path.startswith(("tests/models/", "tests/proofs/")) or path in {
        "scripts/stuck-tests.sh", "scripts/test-apart.sh",
        "scripts/models.py", "scripts/proofs.py", "clippy.toml", "rustfmt.toml",
    }:
        return {"rust"}
    if path.startswith(("assets/", "locales/", "translations/")):
        return DESKTOP | CLIENTS
    if path.startswith(("tests/contracts/", "tests/fixtures/contract", "tests/fixtures/api/", "contracts/")):
        return CONTRACT
    for target in CLIENTS | {"server"}:
        if path == f"scripts/build-{target}.sh":
            return {target}
    if path.startswith(("android/", "gradle/", "scripts/android/", "packaging/android/")) or path in {
        "gradlew", "gradlew.bat", "gradle.properties",
    } or path.endswith((".gradle", ".gradle.kts")):
        return {"android"}
    if path.startswith(("web/", "scripts/web/", "packaging/web/")):
        return {"web"}
    if path.startswith(("packaging/server/", "scripts/server/")) or (
        path.startswith("packaging/") and path.endswith(".service")
    ):
        return {"server"}
    if path.startswith(("tests/fixtures/", "tests/screens/", "packaging/", "fuzz/",
                        "third_party/", ".github/actions/setup-build/")):
        return DESKTOP
    # Includes shared CI scripts, this classifier, the toolchain and new paths.
    return ALL


def classify(base, head, push=False):
    try:
        jobs = set()
        cargo = []
        for status, path in changed_paths(base, head):
            if path in ROOTS or path.startswith("crates/"):
                cargo.append((status, path))
            else:
                jobs.update(other_jobs(path))
        if cargo and not ALL <= jobs:
            jobs.update(cargo_jobs(base, head, cargo, push))
        return jobs
    except (OSError, subprocess.CalledProcessError, tarfile.TarError, ValueError, KeyError, TypeError) as error:
        print(f"Checking all targets ({error!r})", file=sys.stderr)
        return ALL


def outputs(jobs):
    return {
        "all": ALL <= jobs,
        "docs-only": not jobs,
        "version-only": jobs == {"version-only"},
        "desktop": bool(DESKTOP & jobs),
        **{name: name in jobs for name in sorted(ALL)},
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("base", nargs="?")
    parser.add_argument("head", nargs="?")
    parser.add_argument("--push", action="store_true", help="also test release bumps on main")
    args = parser.parse_args()
    jobs = classify(args.base, args.head, args.push) if args.base and args.head else ALL
    for key, value in outputs(jobs).items():
        print(f"{key}={str(value).lower()}")
