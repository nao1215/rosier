"""Store submission constraints that also run without a Windows SDK."""
import argparse
from pathlib import Path
import struct
from tempfile import TemporaryDirectory
import unittest
import xml.etree.ElementTree as ET

from store import ARCHITECTURES, prepare, store_version


class StorePackageTest(unittest.TestCase):
    def test_version(self):
        for version in ("1.0.0.0", "1.10.2.0", "65535.65535.65535.0"):
            self.assertEqual(store_version(version), version)
        for version in ("", "0.10.1.0", "1.2.3.1", "65536.0.0.0", "1.65536.0.0",
                        "1.0.65536.0", "1.0.0", "01.0.0.0", "1.2.3-beta.1"):
            with self.subTest(version=version), self.assertRaises(argparse.ArgumentTypeError):
                store_version(version)

    def test_staged_manifest_and_logos(self):
        for target, (arch, machine) in ARCHITECTURES.items():
            with self.subTest(arch=arch), TemporaryDirectory() as tmp:
                stage = Path(tmp)
                header = bytes(60) + struct.pack("<I4sH", 64, b"PE\0\0", machine)
                for name in ("rosier.exe", "libmpv-2.dll", "vulkan-1.dll"):
                    (stage / name).write_bytes(header)
                other = next(t for t in ARCHITECTURES if t != target)
                with self.assertRaises(ValueError):
                    prepare(stage, "1.10.2.0", other)
                prepare(stage, "1.10.2.0", target)
                root = ET.parse(stage / "AppxManifest.xml")
                self.assertEqual(root.find("{*}Identity").attrib, {
                    "Name": "nao1215.Rosier", "Version": "1.10.2.0", "ProcessorArchitecture": arch,
                    "Publisher": "CN=6F4F0898-AE87-4C36-B70A-4CA8E3AE3792",
                })
                self.assertEqual(root.findtext("{*}Properties/{*}PublisherDisplayName"), "nao1215")
                self.assertEqual([c.get("Name") for c in root.find("{*}Capabilities")], ["runFullTrust"])
                visual = root.find(".//{*}VisualElements")
                for size, path in [(44, visual.get("Square44x44Logo")), (150, visual.get("Square150x150Logo")),
                                   (50, root.findtext("{*}Properties/{*}Logo"))]:
                    png = (stage / path.replace("\\", "/")).read_bytes()
                    self.assertEqual(png[:8], b"\x89PNG\r\n\x1a\n")
                    self.assertEqual(struct.unpack(">II", png[16:24]), (size, size))


if __name__ == "__main__":
    unittest.main()
