# One remote owner

Run commands as the library owner. Set `ROSIER_SERVER_DATABASE` and
`ROSIER_SERVER_CONFIG` to the paths used by `rosier-server init`.
Protect their directory and backups with the owner's OS account. A local
operator who can replace these files can recover the owner. There is no
signup, default password or remote reset. The desktop lock is independent.

1. Run `rosier-server owner provision`. Type the new password twice (15–1024
   characters). Terminal input is hidden. For unattended use supply two lines
   on a private pipe. Keep secrets out of shell history and process arguments.
2. Run `rosier-server owner enroll` locally. Add the displayed Base32 secret to
   an authenticator. Enter its six digits to confirm. Save the eight recovery
   codes offline. Clear the terminal and any scrollback. Supply one fresh code
   as `factor` alongside the password. Enrollment applies even on loopback.
3. Run `rosier-server serve`. On a lost device use `owner devices` and
   `owner revoke ID`, or `owner revoke-all`. Run `owner enroll` again to
   replace a seed and all remaining recovery codes. Each change ends all
   sessions.
4. `owner reset-mfa` removes the second factor. `owner recover` also replaces
   the password. Both rotate keys and block public logins until reenrollment.
   Keep public access offline during recovery.

Schema 3 adds `server_owner`, `server_session`, `server_recovery` and
`server_audit` to the library. Audit holds the last 512 owner changes,
logins, failures, renewals and revocations with time and event type only.
The adjacent `.owner.json` holds a random key and optional seed under mode
0600 on Unix. Protect the directory with equivalent ACLs on other systems.
A generation ties the two files together. A mismatch or missing key file
requires local recovery. Stop both programs before restoring a consistent
backup. An older backup may restore an old password or used recovery codes.
Recover and reenroll before reconnecting. A new random session key on each
start makes all old cookies and tokens unusable, including restored ones.

## Authentication review

- [Password storage](https://cheatsheetseries.owasp.org/cheatsheets/Password_Storage_Cheat_Sheet.html).
  RustCrypto Argon2id v19 uses 64 MiB, three passes, one lane, a fresh random
  128-bit salt and a 256-bit output. Budget 64 MiB of hash memory for the
  single concurrent server verification plus 64 MiB per local provisioning
  process. A busy verifier returns 503. Hashing holds no SQLite transaction.
- [Authentication](https://cheatsheetseries.owasp.org/cheatsheets/Authentication_Cheat_Sheet.html).
  The service admits five attempts per source and twenty per owner in a
  rolling minute before hashing. Restart clears these in-memory limits.
  Unknown owner, wrong password and failed second factor return the same
  401. [RFC 6238](https://www.rfc-editor.org/rfc/rfc6238) uses SHA-1 with a
  30-second step and one adjacent step in either direction. Keep clocks in
  sync. The database consumes each successful login step or recovery digest
  atomically with issuance.
- [Session management](https://cheatsheetseries.owasp.org/cheatsheets/Session_Management_Cheat_Sheet.html).
  Each login issues 256-bit random credentials. Present the old credential
  when signing in again to retire that session. Only keyed digests and a
  separate public device handle enter SQLite. Idle expiry is 30 minutes,
  absolute expiry 24 hours. Native access lasts five minutes. Renew with the
  single-use renewal bearer and replace both secrets in OS-protected storage.
  Never forward them across origins. Browser login requires the configured
  HTTPS Origin. Use the host-only Secure, HttpOnly, SameSite=Strict cookie
  and echo the session's CSRF token in X-CSRF-Token on writes. Keep the
  token in memory. Never put credentials in URLs or Web storage.

See the [wire contract](../api/v1/openapi.json) for requests and responses.
Run `python3 crates/rosier-server/tests/api/check.py` with the release
binary and runn 1.12 on PATH. It creates only temporary libraries.
