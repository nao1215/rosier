# 0003. One local library and two version numbers

## Ownership

Both executables run as the library owner on the same host. They use
`rosier-store` to open one local SQLite file. WAL requires local shared
memory. Keep the database off network filesystems. The desktop runs on its
own. The server commands in this change administer a file locally.

`rosier-core` defines the library and source identities, item numbers,
favorites, stars, tag changes and reading positions. The heart means
membership in favorites. The store keeps the native bytes of paths in BLOBs,
maps rows directly to media entries and runs the scan and replacement rules.
The desktop still supplies its excluded directories, board and search
conversions and the lifetime of a private session.

## Version numbers

Releases through 0.27.0 used SQLite's `user_version` for work on existing
data. Some library files from before extraction have already been cleaned.

| user_version | Meaning |
| --- | --- |
| 0 | Invalidate missing capture dates for the newly supported raw formats. |
| 1 through 3 | Dates handled. Invalidate cached prompts. |
| 4 | Prompts handled. Deleted bytes may still need cleanup. |
| 5 | Cleanup complete, or a new file with no old data. |

An existing reader can prevent the truncating checkpoint after `VACUUM`.
The desktop retries cleanup while the value is 4. Advancing this counter
for schema changes could skip cleanup, and retrying cleanup could erase a
schema version. Reserve it for the existing work.

Schema 0 means a legacy library without the singleton `library` row.
Schema 1 adds that table, whose row holds `version` and a random 16-byte
`id`. The ID survives moving and backing up the file. Future migrations
increment `library.version`. Keep compatible changes additive. The first
migration also brings older columns, triggers and indexes up to date,
including the source change counter. Existing item numbers stay in place.

## Opening and upgrading

Ordinary opens resolve the existing path and omit SQLite's create flag.
A writer checks that SQLite actually granted write access. Initialization
builds a complete file beside the requested path, closes it and publishes
it without replacing an existing file. The viewer and `rosier add` initialize the
chosen path on first use, including a missing `ROSIER_DB`. Only the server
requires explicit creation with `rosier-server init PATH`. Neither program
falls back to another file. The server rejects known network filesystem
types on Linux and UNC paths on Windows. Mounts such as remote FUSE and
mapped drives may look local. The operator must ensure local storage. The developer-only `index` command also builds
new benchmark and screenshot libraries and reports the path it initialized.

A cold WAL database can acquire side files even on a read-only open. With
no log or rollback journal, a read-only immutable probe checks for newer
versions first. Normal opens check again through SQLite with its locking
and WAL processing. Only these normal connections serve reads. Writers
suppress checkpoint on close until the version is accepted. They enable
foreign keys and secure deletion and require WAL.

1. Check both counters before changing the file. A current open needs no
   migration lock. The desktop also checks before creating session files.
2. For an upgrade, acquire SQLite's writer lock with `BEGIN IMMEDIATE` and
   read both counters again. Another process may have finished meanwhile.
3. Before changing rows or schema, take a consistent backup from a separate
   reader under the lock. `VACUUM INTO` includes committed WAL pages and
   omits deleted content. Sync the unique `rosier-before-v3-*.bak` beside
   the library. A backup failure aborts the upgrade.
4. If private sources or tags exist, keep the snapshot in a SQLite temporary
   database through commit instead. A permanent copy would retain those
   rows after private mode ends. Recovery after interruption relies on
   SQLite rollback. Only the first desktop viewer may forget a crashed
   viewer's private sources.
5. Install the additive changes, run outstanding invalidations, write
   the ID and version, verify the row and commit together. A failure before
   commit leaves the previous schema usable. Cleanup retains its own retry.

## Compatibility

| File | Desktop and server inspection | Desktop writer or server migrate |
| --- | --- | --- |
| Missing | Desktop info reports absence. Server info fails. | Desktop creates on first use. Server requires init. |
| 0.27.0, schema 0, marker 4 | Read without assigning an ID. | Upgrade once to 3 and retain 4 until cleanup. |
| Pre-extraction, schema 0, marker 5 | Read without assigning an ID. | Upgrade once to 3 and retain 5. |
| Schema 1, marker 4 or 5 | Report resolved path and ID. | Add revisions and empty server tables. Keep ID and marker. |
| Schema 2, marker 4 or 5 | Report resolved path and ID. | Add empty server tables. Keep ID and marker. |
| Schema 3, marker 4 or 5 | Report resolved path and ID. | Keep ID. Skip migration. |
| Future schema or marker above 5 | Refuse. | Refuse before changing the library. |

The store tests generate the release fixture from frozen SQL and sample
rows, including an invalid UTF-8 book name. They exercise the migration
lock, rollback, backup and cleanup. Build both release binaries and run
`python3 scripts/test_shared_library.py` to exercise both programs against
fresh, previous-release and current libraries in temporary directories.

## Concurrent access

Schema 2 adds `mark_revision`. Version 1 writers must upgrade before
sharing this file. A write compares library ID, item number, size, both
parts of mtime and the observed counter for favorite, stars or position
under BEGIN IMMEDIATE. Clearing a value keeps the counter. A replacement
gets a fresh item number and loses the old counters. An in-place edit
keeps saved stars and invalidates outstanding edits through its new
content version. Desktop edits from the same read can follow consecutive
writes by that desktop. A conflict reports the current revision through
the existing save error channel. Reload the library before retrying it.

Each scanner captures the source number, path and changes before filesystem
work. It validates them under the writer lock and retries an overtaken
scan up to five attempts. The service serializes reconciliation and waits
up to two seconds for SQLite. A dismounted drive retains its marks.

An observer can hold a single `db::open_read_only` handle off the UI
thread and compare `Store::data_version()` between polls. Sample before
reading. Changes while reading then cause another refresh. The worker
supervisor does this to refresh exclusions. Separate connections in the
same process also count. The handle holds no read transaction between
polls, so desktop cleanup can truncate the WAL while the service runs.
Only the desktop owns private session cleanup.

A local playback sample can be newer than a change in another window
even if the grid has not been reloaded. The saver uses the most recent
position revision only if it predates that sample on the shared host
clock. It compares the revision again under the write lock. A clock
adjustment can affect this ordering. API preconditions always use the
exact client revision. The legacy merge by watch time remains available
for unversioned local inputs.
