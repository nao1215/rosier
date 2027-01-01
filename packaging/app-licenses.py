#!/usr/bin/env python3
"""Writes crates/rosier/assets/licenses.json.gz, the licenses the settings window shows.

It holds the name, the version and the license texts of every Rust crate
compiled into a release (as cargo-about finds them, see about.toml), and those
of the C libraries and icons listed in third_party/README.

    python3 packaging/app-licenses.py

Run it after a change of Cargo.lock. The tests of crates/rosier/src/licenses.rs fail while the
file and Cargo.lock differ. It needs cargo-about 0.9.2 (see
packaging/third-party-licenses.sh).
"""

import gzip
import json
import pathlib
import subprocess
import tomllib

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / "crates/rosier/assets" / "licenses.json.gz"
THIRD_PARTY = ROOT / "third_party"

GPL = ["licenses/GPL-2.0.txt", "licenses/GPL-3.0.txt", "licenses/LGPL-2.1.txt", "licenses/LGPL-3.0.txt"]
# Where the source of the two libraries the Windows and macOS builds carry is.
SOURCE = """{name} ({home}) comes with rosier on Windows and macOS. The builds are licensed under the GNU GPL, version 2 or later, and parts of them under the GNU LGPL. The texts follow.

Source on Windows
The build is from https://github.com/shinchiro/mpv-winbuild-cmake. LIBMPV.txt beside rosier.exe names it and says where its source is.

Source on macOS
The build is from Homebrew (https://brew.sh/). third_party/homebrew/LIBRARIES.txt in the app's Contents/Resources lists each library with its version, its license and the source it was built from.
"""

# name, group, license, a text to start with, files under third_party
LIBRARIES = [
    ("FFmpeg", "bundled", "GPL-2.0-or-later", SOURCE.format(name="FFmpeg", home="https://ffmpeg.org/"), GPL),
    ("libmpv", "bundled", "GPL-2.0-or-later", SOURCE.format(name="libmpv", home="https://mpv.io/"), GPL),
    (
        "libjpeg-turbo",
        "media",
        "BSD-3-Clause AND IJG",
        "This software is based in part on the work of the Independent JPEG Group.",
        ["libjpeg-turbo-LICENSE.md", "libjpeg-turbo-README.ijg"],
    ),
    ("libwebp", "media", "BSD-3-Clause", None, ["libwebp-COPYING", "libwebp-PATENTS"]),
    ("ArtCNN", "media", "MIT", None, ["artcnn-LICENSE"]),
    ("Lucide", "icons", "ISC", None, ["lucide-LICENSE"]),
]


def cargo_about():
    args = ["cargo", "about", "generate", "--manifest-path", "crates/rosier/Cargo.toml", "--locked", "--fail", "--features", "vendored-turbojpeg", "--format", "json"]
    version = subprocess.run(["cargo", "about", "--version"], capture_output=True, text=True, check=True).stdout
    if version.strip() != "cargo-about 0.9.2":
        raise SystemExit(f"cargo-about 0.9.2 is needed, not {version.strip()}")
    return json.loads(subprocess.run(args, stdout=subprocess.PIPE, text=True, check=True, cwd=ROOT).stdout)


def main():
    texts = []

    def text(license_name, body):
        entry = {"name": license_name, "text": body.replace("\r\n", "\n").strip("\n")}
        if entry not in texts:
            texts.append(entry)
        return texts.index(entry)

    crates = {}
    licenses = sorted(cargo_about()["licenses"], key=lambda one: (one["id"], one["text"]))
    for one in licenses:
        n = text(one["name"], one["text"])
        for user in one["used_by"]:
            crate = user["crate"]
            if crate["name"] in ("rosier", "rosier-core", "rosier-media", "rosier-store"):
                continue
            found = crates.setdefault((crate["name"], crate["version"]), {"ids": set(), "texts": []})
            found["ids"].add(one["id"])
            if n not in found["texts"]:
                found["texts"].append(n)

    libraries = []
    for name, group, license_id, intro, files in LIBRARIES:
        used = [text("", intro)] if intro else []
        used += [text(pathlib.Path(f).name, (THIRD_PARTY / f).read_text(encoding="utf-8")) for f in files]
        libraries.append({"name": name, "group": group, "license": license_id, "texts": used})

    # The crates of Cargo.lock that no release holds (for tests, or for
    # another system), so the tests see each crate that came or went.
    lock = tomllib.loads((ROOT / "Cargo.lock").read_text(encoding="utf-8"))
    locked = {(p["name"], p["version"]) for p in lock["package"] if "source" in p}
    if missing := set(crates) - locked:
        raise SystemExit(f"not in Cargo.lock: {sorted(missing)}")

    data = {
        "libraries": libraries,
        "crates": [
            {"name": n, "version": v, "license": " AND ".join(sorted(c["ids"])), "texts": c["texts"]}
            for (n, v), c in sorted(crates.items(), key=lambda kv: (kv[0][0].lower(), kv[0]))
        ],
        "left_out": [f"{n} {v}" for n, v in sorted(locked - set(crates))],
        "texts": texts,
    }
    raw = json.dumps(data, ensure_ascii=False, separators=(",", ":")).encode()
    OUT.write_bytes(gzip.compress(raw, 9, mtime=0))
    print(f"{OUT.relative_to(ROOT)}: {len(crates)} crates, {len(texts)} texts, {OUT.stat().st_size} bytes")


if __name__ == "__main__":
    main()
