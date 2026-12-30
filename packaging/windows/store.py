"""Pack the staged Windows release payload as an unsigned Store MSIX."""
import argparse
import os
from pathlib import Path
import re
import shutil
from string import Template
import struct
import subprocess
import sys
from tempfile import TemporaryDirectory

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
ARCHITECTURES = {"x86_64": ("x64", 0x8664), "aarch64": ("arm64", 0xAA64)}


def store_version(value):
    if not re.fullmatch(r"[1-9][0-9]{0,4}(?:\.(?:0|[1-9][0-9]{0,4})){2}\.0", value):
        raise argparse.ArgumentTypeError("expected major.minor.build.0 with a positive major")
    if max(map(int, value.split("."))) > 65535:
        raise argparse.ArgumentTypeError("Store version components must be at most 65535")
    return value


def prepare(stage, version, target):
    arch, machine = ARCHITECTURES[target]
    for name in ("rosier.exe", "libmpv-2.dll", "vulkan-1.dll"):
        with (stage / name).open("rb") as binary:
            binary.seek(0x3c)
            binary.seek(int.from_bytes(binary.read(4), "little"))
            if binary.read(6) != b"PE\0\0" + struct.pack("<H", machine):
                raise ValueError(f"{name} is not a {arch} PE binary")

    locales = sorted((ROOT / "crates/rosier/locales").glob("*.ftl"))
    # The first language is the package default. Rosier embeds its translations.
    languages = ["en-US"] + [p.stem for p in locales if p.stem != "en"]
    manifest = Template((HERE / "AppxManifest.xml.in").read_text(encoding="utf-8"))
    (stage / "AppxManifest.xml").write_text(manifest.substitute(
        version=version, arch=arch,
        languages="\n".join(f'    <Resource Language="{lang}"/>' for lang in languages),
    ), encoding="utf-8")
    shutil.copytree(HERE / "Assets", stage / "Assets")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check-version", action="store_true")
    parser.add_argument("version", type=store_version)
    parser.add_argument("target", nargs="?", choices=ARCHITECTURES)
    parser.add_argument("stage", nargs="?", type=Path)
    args = parser.parse_args()
    if args.check_version:
        return
    if not args.stage or not args.target:
        parser.error("packing requires a target and a staged payload directory")
    prepare(args.stage, args.version, args.target)
    arch, _ = ARCHITECTURES[args.target]
    sdk = Path(os.environ["ProgramFiles(x86)"]) / "Windows Kits/10/bin"
    # The x64 SDK tool also runs on the Windows 11 ARM64 runner.
    makeappx = max(sdk.glob("10.*.*.*/x64/makeappx.exe"),
                   key=lambda p: tuple(map(int, p.parents[1].name.split("."))))
    output = ROOT / "dist" / f"Rosier_{args.version}_{arch}.msix"
    output.parent.mkdir(exist_ok=True)
    subprocess.run([makeappx, "pack", "/o", "/d", args.stage, "/p", output], check=True)
    # Exercise what will be uploaded, including the app-local Vulkan loader.
    with TemporaryDirectory() as tmp:
        unpacked = Path(tmp) / "unpacked"
        subprocess.run([makeappx, "unpack", "/p", output, "/d", unpacked], check=True)
        subprocess.run([unpacked / "rosier.exe", "--version"], check=True)
        probe = "import ctypes, sys; sys.exit(0 if ctypes.CDLL(sys.argv[1]).mpv_client_api_version() else 1)"
        subprocess.run([sys.executable, "-c", probe, unpacked / "libmpv-2.dll"], check=True)


if __name__ == "__main__":
    main()
