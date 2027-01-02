# Server security review

Reviewed on 2027-01-02 for the single-owner read API. This review covers
the release server, Caddy configuration and Web bootstrap. Public release
depends on repeating the checks below against the deployed configuration
and accepting the remaining risks. Keep access private if any check fails.
The Web and Android applications still require their own release reviews.

## Trust boundaries

- The local operator controls the SQLite library, backups, file permissions,
  server settings, grants, second factor and Caddy. Both executables run as
  the library owner. The desktop window lock has no effect on the server.
- A browser runs the fixed Web bundle. The native app must validate the
  certificate and canonical origin, keep secrets in OS storage and stop
  before redirects to any other origin. Neither client chooses a file path.
- Caddy terminates TLS and can see passwords, tokens, queries and responses.
  Keep its admin interface off. Avoid request dumps, credentials in command
  lines and access logs containing URLs. No CDN or other proxy is trusted.
- The service accepts HTTP only on loopback. Public requests need the exact
  configured peer and a dedicated secret, Host, forwarded Host, one client
  address and HTTPS scheme. Caddy replaces client-supplied forwarding
  values and the proxy credential. The service rejects chains and conflicting
  forwarding headers. It validates any Origin against the configured value.
  Empty liveness and readiness probes remain local.
- SQLite stores revocable credentials as digests. The service makes the
  authorization decision. A worker's scan and the desktop's metadata cannot
  grant access. No renderer receives a client path. See
  [visibility and file checks](visibility.md) and the
  [authentication review](owner.md).

## Deploy behind Caddy

1. Keep the default private settings until DNS, certificate issuance and
   renewal, persistent Caddy storage and the intended hostname are ready.
   Give Caddy access to the release Web directory and its own storage.
   Keep the library, media, settings and backups outside that directory.
   Build with `scripts/build-web.sh`. Deploy only the resulting Web bundle.
2. Provision the owner and enroll MFA locally. Set the following server
   configuration, substituting the actual DNS name.

   ```json
   {
     "bind": "127.0.0.1:8787",
     "credential_env": "ROSIER_PROXY_SECRET",
     "proxy": {
       "origin": "https://photos.example.org",
       "peer": "127.0.0.1"
     }
   }
   ```

   Use one lowercase DNS name, no credentials, path, query or trailing slash.
   Omit port 443. Include a nonstandard port in both the origin and host.
   Supply the same fresh 32-byte random secret encoded as hex to both
   services via their protected environments. An owner-only file can be
   created using `(umask 077 && openssl rand -hex 32 > proxy.key)` in a
   private directory. Do not reuse an unrelated application credential.
3. Set `ROSIER_HOST=photos.example.org` and `ROSIER_WEB` to the absolute
   release directory for Caddy. Leave `ROSIER_UPSTREAM` at its loopback
   default, or set it to the exact server bind address. Run
   `rosier-server check-config`, then `rosier-server serve`. Validate with
   `caddy validate --config docs/server/Caddyfile` and start Caddy with
   `caddy run --config docs/server/Caddyfile`. Expose only Caddy.
4. Verify [automatic HTTPS](https://caddyserver.com/docs/automatic-https)
   and redirects with a trusted certificate. Monitor renewals. HSTS is sent
   over HTTPS for one year on this host. Use a dedicated host and verify
   TLS before directing users there. Preserve the default
   [reverse proxy header handling](https://caddyserver.com/docs/caddyfile/directives/reverse_proxy).
   Range and If-Range pass through. Never put a public file server on a
   shared media directory.

**Disable access immediately** by stopping Caddy and the service. Run
`rosier-server owner revoke-all` and unshare affected roots. Remove the
proxy and credential settings before returning to private operation.
For key rotation replace the proxy secret in both environments, use
`owner enroll` to rotate owner keys and recovery codes, or `owner recover`
then `owner enroll` after a suspected password compromise. Check settings
and restart. A restart discards the session key. Check backup restoration
offline before exposing any service.

## REST checklist

The [OWASP REST Security Cheat Sheet](https://cheatsheetseries.owasp.org/cheatsheets/REST_Security_Cheat_Sheet.html)
informs the following review.

| Area | Decision and evidence |
| --- | --- |
| HTTPS, access control and workflow | Require MFA for public startup and each public session. Check the session, source, directory, visibility and open file before returning even a validator. Tests cover logout, restart, restore, recovery and changed grants. |
| JWT and API keys | Credentials are opaque and revoked centrally. No JWT parser, algorithm selection or public API keys. The local proxy secret never identifies an owner. |
| HTTP methods and content types | Axum mounts explicit GET, HEAD, POST and DELETE operations. JSON login requires application/json. Success uses a fixed representation. Application errors use problem+json. Framework method errors and transport failures may have empty bodies. No method override or JSONP. |
| Validation and resource use | HTTP/1 upstream permits 32 concurrent connections, 64 headers, a 16 KiB read buffer, 4096-byte URI and 8192-byte body. Body timeout is 5 seconds, processing 10 seconds, connection lifetime 15 seconds. The proxy also bounds header size and timeouts. Maximum 100 results and 256 search characters. One library projection and one password verification at a time. Fixed scan pool. No remote streams or queued decodes are admitted. |
| Rate limits | 120 API requests per client address and 600 across the service in a rolling minute. Login also has per-source and account limits. 429 and 503 responses include Retry-After. Excess connections close before parsing. |
| Management, errors and audit | Local CLI only for provisioning, recovery, sharing and diagnostics. Probes have no body. No paths, authentication material or queries in request logs. Tests check redaction, bounded audit history and identical unavailable responses. |
| Browser security and caching | No CORS opt-in. Strict host-only cookies, exact write Origin and session CSRF token. Private no-store on API responses, nosniff, no-referrer and frame denial. CSP permits the fixed bootstrap hash, local modules and WebAssembly compilation. The application can use inline styles. API responses deny scripts. Only named application assets are served. |
| Sensitive information in requests | Credentials travel in headers or the login body. Searches use GET per contract. Use fetch, avoid history entries and suppress URL logging. Clear client state on logout. |

For CSRF handling see the
[OWASP guidance](https://cheatsheetseries.owasp.org/cheatsheets/Cross-Site_Request_Forgery_Prevention_Cheat_Sheet.html).
The password, session and authentication checklist references and hash budget
are in [owner administration](owner.md).

## Release verification and remaining risks

Build the release server and Web bundle. Run the Rust suite, API schema and
compatibility tests, Spectral with the OWASP ruleset, then run the two
commands below with the same CARGO_TARGET_DIR. The TLS suite needs Caddy,
OpenSSL, runn 1.12, Node, Chrome and NSS certutil on PATH. It creates a
temporary CA, server certificate and isolated browser trust store. The test
binds only loopback and replaces the certificate source and listener ports.
Production settings have no certificate bypass or cross-origin development
exception.

```sh
python3 -B crates/rosier-server/tests/api/check.py
python3 -B crates/rosier-server/tests/api/tls.py
```

The suite checks real Chrome bootstrap and cookie requests, native requests,
untrusted certificates and wrong hostnames, HTTP redirect, forwarded
headers, rate and connection limits, timeout, CSP, MIME, logout and cache
controls. It uses a test upstream for range forwarding. Repeat the browser
test whenever the bootstrap changes and update its CSP hash together with it.

- A compromised host, proxy, local owner or backup can disclose private
  data. TOTP can be phished. Restoring an older database can restore an
  old password or spent recovery code. A local recovery procedure is required.
- Quotas are process-local and reset on restart. Large libraries require a
  full scan of candidate metadata per read. A timed-out blocking operation
  can continue until it returns. Test actual library size and proxy capacity
  before exposure. Query timing and response size can reveal activity.
- File identity depends on local filesystem semantics. Remote filesystems
  and hostile local administrators are outside the trust boundary. Remote
  file authorization is unavailable without the directory adapter.
- This suite cannot verify real DNS, public certificate renewal or external
  routing. It exercises native HTTP credentials without an Android keystore.
  Public media delivery and mark updates require their own tests for limits,
  metadata removal, cache invalidation and revocation during playback.
