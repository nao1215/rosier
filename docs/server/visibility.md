# What the owner shares

Registration in the desktop grants no network access. Run
`rosier-server source share DIRECTORY` locally for each intended public
source. Existing grants from the scan-only service need this approval once.
The private sharing file records the library ID, source ID, canonical path
bytes and directory device and inode. After a mount or directory change,
inspect the new root before approving it. Unshare by source ID. Removing
a source and adding another at the same path never transfers the grant.

The owner may read `GET /api/v1/library`, `GET /api/v1/search?q=...` and
`GET /api/v1/items/{item_id}`. Each page contains only authorized titles
(file names), kinds, public tags, heart and stars, opaque handles, content
versions and validators. File names and public tags themselves can contain
personal data. Review them before sharing. Search covers those labels only.
There are no absolute paths, prompts, location fields, boards, playback
history, suggestions or unfiltered counts. The desktop window lock controls
only the local window.

Every read checks the session, grants, private source flags (even after a
crash), exclusions, nested roots and individual hides. The server binds
each successful scan to a set of file identities held in memory. A source
may be empty until its first service scan completes. A changed or added
file needs a fresh scan. A replacement gets a different remote handle.
Refreshing owner keys also changes these opaque handles. SQLite readers
are released before opening files. Linux uses directory-relative openat2
and disallows link and mount traversal. Other Unix systems use component
opens with no symlinks and device checks. Multiple hard links and special
files are omitted. Platforms without the directory adapter fail closed
for remote reads. Keep application files, backups and configuration outside
shared roots.

Results are private and no-store. There is no result cache. A changed
database or grant during a read forces a fresh decision. Revocation
invalidates pending work before handoff. HEAD and conditional responses
use the same policy. Cursor continuations are bound to the device, filters,
ordering and visible result for at most five minutes. If the result changes,
start again from the first page.

No thumbnails, archive members, pages, originals, ranges or video bytes
are served in this slice. No stream can be active. The media implementation
must check authorization on admission and again after queuing, open the
verified object by descriptor and stop active delivery on invalidation.
Already sent bytes cannot be recalled. Original video can carry embedded
location and other metadata. Do not enable original delivery without a
documented metadata policy and playback revocation tests.
