"""Check the built Web host, using the runner's browser when available."""

from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import threading


site = Path(os.environ.get("CARGO_TARGET_DIR", "target")) / "web"
html = (site / "index.html").read_text()
for fragment in ('<script type="module">', 'import("./rosier_web.js")', 'await init()'):
    if fragment not in html:
        raise SystemExit(f"Missing {fragment} in {site}/index.html")
if "rosier_web_bg.wasm" not in (site / "rosier_web.js").read_text():
    raise SystemExit("Missing Wasm module URL in wasm-bindgen output")
with (site / "rosier_web_bg.wasm").open("rb") as module:
    if module.read(4) != b"\0asm":
        raise SystemExit("Expected a WebAssembly module")

browser = shutil.which("google-chrome") or shutil.which("chromium") or shutil.which("chromium-browser")
if not browser:
    print("Checked the host and module. No Chrome or Chromium on this runner.")
    raise SystemExit(0)

handler = partial(SimpleHTTPRequestHandler, directory=site)
with ThreadingHTTPServer(("127.0.0.1", 0), handler) as server, tempfile.TemporaryDirectory() as profile:
    threading.Thread(target=server.serve_forever, daemon=True).start()
    dom = subprocess.check_output([
        browser, "--headless", "--enable-unsafe-swiftshader", "--dump-dom", "--virtual-time-budget=10000",
        f"--user-data-dir={profile}", f"http://127.0.0.1:{server.server_port}/",
    ], text=True, timeout=30)
    # Only the GPUI frame callback can set this status.
    if '<canvas' not in dom or 'Rosier started.</p>' not in dom:
        raise SystemExit(f"WebAssembly did not start:\n{dom}")
