# 0001. Client and server boundaries

## Why these boundaries

Desktop works without a server. Both programs share one local `rosier.db`.
[SQLite WAL](https://sqlite.org/wal.html) requires both processes on the same
host. One adapter owns the schema and migrations. Remote clients use one
versioned API over HTTPS. They keep no separate index.

Core defines visibility rules and the traits its use cases call.
Both programs can apply the same rules independently of GPUI, HTTP and SQLite.

## Allowed dependencies

Arrows point to dependencies. Names omit `rosier-`. Desktop is `rosier` today.

```text
core, api, media  (no workspace dependencies)
store           → core, media
server          → server-handlers, api, core, store, media
server-handlers → api, core
client          → api, core
ui              → client
web             → ui, client
android         → ui, client
desktop         → core, store, media
```

Core owns library identities. It has no UI, network, SQL, runtime, codecs
or file access. API holds only wire types. Store indexes files and maps rows
to library types. Media uses `rusqlite` only for previews inside `.clip` files.

HTTP handlers map API types to narrow core interfaces. Only server startup
wires storage, authentication and media. The server has no GPUI dependency.

Client owns state and a transport interface. UI holds portable GPUI views.
Web and Android supply transport, OS services and rendering. No remote
client may pull in storage, SQLite, native media, server or desktop code,
even indirectly. Desktop screens stay in desktop.

## Checks

Run `scripts/check-boundaries.sh` on Linux locally and in CI. It checks
rustfmt, runs workspace Clippy with warnings denied and runs `boundaries.rs`.
Inherit workspace lints and explain exceptions.

The test follows Cargo package IDs offline. It checks cycles and forbidden
paths per target with all features and with release features. Each member
needs a role. Between members, the only dev dependency is desktop to media.
There are no build dependencies between members. Explain allowlist changes
here and add a regression test.

Cargo cannot see calls inside a crate. Keep the desktop ArchUnitRust rules
in `architecture.rs`. Check handler imports there if handlers start as a
module. Require Android Lint and Kotlin formatting when Android lands.
Lint Web glue when it lands.
