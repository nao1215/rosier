"""Release TLS integration. Run after scripts/build-web.sh and the server tests."""
import http.client
import http.server
import threading
import json
import os
from pathlib import Path
import secrets
import socket
import ssl
import subprocess
import time
import unittest

from check import HERE, ROOT, PASSWORD, Service


def port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def certificates(work):
    def openssl(*args):
        subprocess.run(["openssl", *args], cwd=work, check=True, capture_output=True)
    openssl("req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "1",
            "-keyout", "ca.key", "-out", "ca.crt", "-subj", "/CN=Rosier local test CA",
            "-addext", "basicConstraints=critical,CA:TRUE", "-addext", "keyUsage=critical,keyCertSign,cRLSign")
    openssl("req", "-newkey", "rsa:2048", "-nodes", "-keyout", "server.key",
            "-out", "server.csr", "-subj", "/CN=localhost")
    (work / "extensions").write_text("subjectAltName=DNS:localhost\nextendedKeyUsage=serverAuth\n")
    openssl("x509", "-req", "-in", "server.csr", "-CA", "ca.crt", "-CAkey", "ca.key",
            "-CAcreateserial", "-extfile", "extensions", "-out", "server.crt", "-days", "1")
    return ssl.create_default_context(cafile=str(work / "ca.crt"))


class Public(Service):
    def setUp(self):
        super().setUp()
        self.tls = port()
        self.http = port()
        self.host = f"localhost:{self.tls}"
        self.origin = "https://" + self.host
        self.secret = secrets.token_urlsafe(32)
        self.env = dict(os.environ, ROSIER_PROXY_SECRET=self.secret)
        self.configure()

    def configure(self, origin=None, peer="127.0.0.1"):
        self.config.write_text(json.dumps({
            "proxy": {"origin": origin or self.origin, "peer": peer},
            "credential_env": "ROSIER_PROXY_SECRET"
        }))

    def start_tls(self, upstream=None):
        _, self.codes = self.enroll()
        self.context = certificates(self.work)
        self.start()
        bundle = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")).resolve() / "web"
        self.assertTrue((bundle / "rosier_web_bg.wasm").is_file(), "run scripts/build-web.sh")
        env = dict(self.env, HOME=str(self.work), XDG_DATA_HOME=str(self.work / "data"),
                   XDG_CONFIG_HOME=str(self.work / "config"), ROSIER_HOST=self.host,
                   ROSIER_WEB=str(bundle), ROSIER_UPSTREAM=upstream or self.address)
        # Only listener ports, bind and certificate source differ from deployment.
        config = (ROOT / "docs/server/Caddyfile").read_text()
        config = config.replace("admin off", f"admin off\n http_port {self.http}")
        config = config.replace("# Caddy obtains", "bind 127.0.0.1\n tls server.crt server.key\n # Caddy obtains")
        (self.work / "Caddyfile").write_text(config)
        with (self.work / "caddy.log").open("w") as log:
            proxy = subprocess.Popen(["caddy", "run", "--config", "Caddyfile"],
                                     cwd=self.work, env=env, stdout=log, stderr=log)
        def stop():
            if proxy.poll() is None:
                proxy.terminate()
                proxy.wait(8)
        self.addCleanup(stop)
        for _ in range(200):
            self.assertIsNone(proxy.poll(), (self.work / "caddy.log").read_text())
            try:
                with socket.create_connection(("127.0.0.1", self.tls), timeout=.3):
                    return
            except OSError:
                time.sleep(.03)
        self.fail("Caddy did not listen")

    def connection(self):
        return http.client.HTTPSConnection(self.host, timeout=12, context=self.context)

    def browser(self):
        home = self.work / "browser"
        for base in (".pki", ".local/share/pki"):
            store = home / base / "nssdb"
            store.mkdir(parents=True)
            args = ["certutil", "-d", f"sql:{store}"]
            subprocess.run(args + ["-N", "--empty-password"], check=True)
            subprocess.run(args + ["-A", "-n", "Rosier test root", "-t", "C,,",
                                   "-i", self.work / "ca.crt"], check=True)
        env = dict(os.environ, HOME=str(home), TEST_PASSWORD=PASSWORD, TEST_FACTOR=self.codes[1],
                   TEST_ORIGIN=self.origin, XDG_DATA_HOME=str(home / ".local/share"),
                   XDG_CONFIG_HOME=str(home / ".config"))
        subprocess.run(["node", HERE / "browser.mjs"], env=env, check=True, timeout=40)

    def test_fail_closed(self):
        self.cli("serve", success=False)
        self.cli("check-config", success=False)
        self.enroll()
        for origin in ["http://localhost", self.origin + "/", self.origin + "?bad",
                       "https://user@localhost", "https://*.example.org", "https://example.org:0"]:
            self.configure(origin)
            self.cli("serve", success=False)
        self.configure(peer="192.0.2.1")
        self.cli("serve", success=False)
        self.configure()
        self.cli("check-config")
        self.env["ROSIER_PROXY_SECRET"] = "short"
        self.cli("serve", success=False)
        del self.env["ROSIER_PROXY_SECRET"]
        self.cli("serve", success=False)

    def test_tls_and_browser(self):
        self.start_tls()
        plain = http.client.HTTPConnection("127.0.0.1", self.http, timeout=5)
        plain.request("GET", "/", headers={"Host": f"localhost:{self.http}"})
        redirected = plain.getresponse()
        self.assertEqual(redirected.status, 308)
        self.assertEqual(redirected.headers["Location"], self.origin + "/")
        plain.close()
        for untrusted in [http.client.HTTPSConnection(self.host, timeout=5),
                          http.client.HTTPSConnection("127.0.0.1", self.tls, context=self.context, timeout=5)]:
            with self.assertRaises(ssl.SSLError):
                untrusted.connect()
        conn = self.connection()
        conn.request("GET", "/rosier_web_bg.wasm", headers={"Range": "bytes=0-3"})
        wasm = conn.getresponse()
        self.assertEqual(wasm.status, 206)
        self.assertEqual(wasm.read(), b"\0asm")
        self.assertEqual(wasm.headers["Content-Type"], "application/wasm")
        self.assertIn("'wasm-unsafe-eval'", wasm.headers["Content-Security-Policy"])
        self.assertIn("frame-ancestors 'none'", wasm.headers["Content-Security-Policy"])
        conn.close()
        self.runn("cookies", url=self.origin, TEST_FACTOR=self.codes[2], SSL_CERT_FILE=str(self.work / "ca.crt"))
        self.browser()

    def test_cookie_csrf_origin_cache_and_logout(self):
        self.start_tls()
        body = dict(password=PASSWORD, device_name="Test browser", factor=self.codes[0])
        for headers in [{}, {"Origin": "null"}, {"Origin": "https://other.invalid"}]:
            self.request("POST", "/sessions", 401, body=body, **headers)
        session = self.request("POST", "/sessions", 201, body=body, Origin=self.origin)
        cookie, *attrs = self.headers["Set-Cookie"].split("; ")
        self.assertEqual(attrs, ["Path=/api/v1", "Secure", "HttpOnly", "SameSite=Strict"])
        self.assertNotIn("access_token", session)
        self.assertIn("max-age=31536000", self.headers["Strict-Transport-Security"])
        self.assertIn("frame-ancestors 'none'", self.headers["Content-Security-Policy"])
        self.assertEqual(self.headers["X-Content-Type-Options"], "nosniff")
        self.assertEqual(self.headers["Referrer-Policy"], "no-referrer")
        self.assertNotIn("Access-Control-Allow-Origin", self.headers)
        self.request("GET", "/library", 401, Cookie=cookie, Origin="https://other.invalid")
        self.request("GET", "/library", 200, Cookie=cookie)
        old_cookie = cookie
        old_csrf = session["csrf_token"]
        body["factor"] = self.codes[1]
        session = self.request("POST", "/sessions", 201, body=body, Cookie=cookie, Origin=self.origin)
        cookie = self.headers["Set-Cookie"].split(";")[0]
        self.assertNotEqual(old_cookie, cookie)
        self.assertNotEqual(old_csrf, session["csrf_token"])
        self.request("GET", "/library", 401, Cookie=old_cookie)
        auth = {"Cookie": cookie, "Origin": self.origin}
        self.request("DELETE", "/sessions/current", 401, **auth, **{"X-CSRF-Token": old_csrf})
        self.request("DELETE", "/sessions/current", 401, **auth)
        self.request("DELETE", "/sessions/current", 401, **auth, **{"X-CSRF-Token": "wrong"})
        csrf = {"X-CSRF-Token": session["csrf_token"]}
        self.request("DELETE", "/sessions/current", 401, Cookie=cookie, **csrf)
        self.request("DELETE", "/sessions/current", 204, **auth, **csrf)
        self.assertIn("Max-Age=0", self.headers["Set-Cookie"])
        self.request("GET", "/library", 401, Cookie=cookie)
        for secret in [cookie, self.secret, PASSWORD, session["csrf_token"], self.codes[0]]:
            self.assertNotIn(secret, self.log.read_text() + (self.work / "caddy.log").read_text())

    def test_native_trust_limits_and_mfa_reset(self):
        self.start_tls()
        session = self.login(factor=self.codes[0])
        # A Range request through the proxy must reach the same policy and
        # return the same body as a regular request for an unavailable item.
        access = session["access_token"]
        self.assertEqual(self.request("GET", "/items/missing", 404, access, Range="bytes=0-3"),
                         self.request("GET", "/items/missing", 404, access))
        trusted = {"Host": self.host, "Authorization": "Bearer " + access,
                   "X-Forwarded-Host": self.host, "X-Forwarded-Proto": "https",
                   "X-Forwarded-For": "192.0.2.1", "X-Rosier-Proxy": self.secret}
        for replacement in [{"Host": "other.invalid"}, {"X-Rosier-Proxy": "unknown"},
                            {"X-Forwarded-Proto": "http"}, {"X-Forwarded-Host": "other.invalid"},
                            {"X-Forwarded-For": "192.0.2.1, 127.0.0.1"}, {"Forwarded": "proto=https"}, {}]:
            # The last case carries the right headers from the wrong peer.
            addr = ("127.0.0.2", 0) if not replacement else None
            conn = http.client.HTTPConnection(self.address, timeout=5, source_address=addr)
            conn.request("GET", "/api/v1/library", headers=trusted | replacement)
            self.assertEqual(conn.getresponse().status, 401)
            conn.close()
        self.request("GET", "/library?limit=101", 400, access)
        self.request("GET", "/search?q=" + "a" * 4100, 400, access)
        self.request("POST", "/sessions/native", 400, body={"password": "a" * 8200})
        self.cli("owner", "reset-mfa")
        self.current(session, 401)
        self.login(401)

    def test_proxy_preserves_range(self):
        # Isolate Caddy's byte handling before Rosier implements streaming.
        class Stub(http.server.BaseHTTPRequestHandler):
            def do_GET(self):
                if self.headers.get("Range") != "bytes=1-2" or self.headers.get("If-Range") != '"v1"':
                    self.send_error(400)
                    return
                self.send_response(206)
                self.send_header("Content-Range", "bytes 1-2/5")
                self.send_header("Content-Length", "2")
                self.end_headers()
                self.wfile.write(b"bc")

            def log_message(self, *args):
                pass

        with http.server.HTTPServer(("127.0.0.1", 0), Stub) as server:
            self.start_tls(f"127.0.0.1:{server.server_port}")
            worker = threading.Thread(target=server.handle_request, daemon=True)
            server.timeout = 5
            worker.start()
            conn = self.connection()
            conn.request("GET", "/api/v1/test", headers={"Range": "bytes=1-2", "If-Range": '"v1"'})
            response = conn.getresponse()
            self.assertEqual(response.status, 206)
            self.assertEqual(response.headers["Content-Range"], "bytes 1-2/5")
            self.assertEqual(response.read(), b"bc")
            conn.close()
            worker.join(6)

    def test_bound_connections_and_local_probes(self):
        self.start_tls()
        conn = http.client.HTTPConnection(self.address, timeout=5)
        conn.request("GET", "/readyz")
        response = conn.getresponse()
        self.assertEqual((response.status, response.read()), (200, b""))
        conn.close()
        conn = self.connection()
        conn.request("GET", "/readyz")
        self.assertEqual(conn.getresponse().status, 404)
        conn.close()
        sockets = []
        try:
            for _ in range(32):
                sockets.append(socket.create_connection(tuple_address(self.address), timeout=3))
            with socket.create_connection(tuple_address(self.address), timeout=3) as excess:
                self.assertEqual(excess.recv(1), b"")
        finally:
            for held in sockets:
                held.close()

    def test_rate_and_timeout(self):
        self.start_tls()
        conn = socket.create_connection(tuple_address(self.address), timeout=8)
        conn.sendall(b"POST /api/v1/sessions HTTP/1.1\r\nHost: " + self.host.encode()
                     + b"\r\nX-Forwarded-Host: " + self.host.encode()
                     + b"\r\nX-Forwarded-For: 192.0.2.2\r\nX-Forwarded-Proto: https"
                     + b"\r\nX-Rosier-Proxy: " + self.secret.encode()
                     + b"\r\nContent-Length: 10\r\n\r\na")
        self.assertIn(b" 408 ", conn.recv(1024))
        conn.close()
        for n in range(121):
            self.request("GET", "/library", 401 if n < 120 else 429,
                         **{"X-Forwarded-For": f"192.0.2.{n + 1}"})
        self.assertIn("Retry-After", self.headers)


def tuple_address(address):
    host, number = address.rsplit(":", 1)
    return host, int(number)


if __name__ == "__main__":
    unittest.main()
