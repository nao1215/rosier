CREATE TABLE IF NOT EXISTS source (
    id    INTEGER PRIMARY KEY,
    path  BLOB NOT NULL UNIQUE,
    added INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS item (
    id        INTEGER PRIMARY KEY,
    source_id INTEGER NOT NULL REFERENCES source(id) ON DELETE CASCADE,
    path      BLOB NOT NULL UNIQUE,
    kind      INTEGER NOT NULL,
    size      INTEGER NOT NULL,
    mtime     INTEGER NOT NULL,
    -- Not 0 when the last scan did not find the file: 1 when its source
    -- folder was there (deleted), 2 when it was not (a drive taken out).
    -- Kept so playlists can show it as missing instead of losing it.
    missing   INTEGER NOT NULL DEFAULT 0,
    -- The nanoseconds of mtime (see Entry::mtime_ns); added after 0.10.2, so
    -- 0 in rows indexed before it until the next scan reads them.
    mtime_ns  INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS item_source ON item(source_id);
-- The highest number of an item deleted. New ones go on from there, as another
-- rosier may still have marks for the file that had it.
CREATE TABLE IF NOT EXISTS last_gone (
    one INTEGER PRIMARY KEY CHECK (one = 1),
    id  INTEGER NOT NULL
);
CREATE TRIGGER IF NOT EXISTS item_gone AFTER DELETE ON item BEGIN
    INSERT INTO last_gone (one, id) VALUES (1, OLD.id)
        ON CONFLICT(one) DO UPDATE SET id = MAX(id, excluded.id);
END;
-- The same for the folders of the library. A question about one that was taken out is not
-- answered for another.
CREATE TABLE IF NOT EXISTS last_source_gone (
    one INTEGER PRIMARY KEY CHECK (one = 1),
    id  INTEGER NOT NULL
);
CREATE TRIGGER IF NOT EXISTS source_gone AFTER DELETE ON source BEGIN
    INSERT INTO last_source_gone (one, id) VALUES (1, OLD.id)
        ON CONFLICT(one) DO UPDATE SET id = MAX(id, excluded.id);
END;
-- How many files were renamed, which no sum over the files tells.
CREATE TABLE IF NOT EXISTS case_renames (
    one INTEGER PRIMARY KEY CHECK (one = 1),
    n   INTEGER NOT NULL
);
-- Folders inside a source that the user chose to hide (files untouched).
CREATE TABLE IF NOT EXISTS excluded (
    path BLOB PRIMARY KEY
);
-- Files the user hid from the library one by one (files untouched).
CREATE TABLE IF NOT EXISTS hidden_item (
    item_id INTEGER PRIMARY KEY REFERENCES item(id) ON DELETE CASCADE
);
-- What rosier knows about each video: its length (read once in the
-- background, for the tiles) and where the user stopped watching it. For a
-- book, its page count and the first page shown where the user stopped.
CREATE TABLE IF NOT EXISTS watch (
    item_id  INTEGER PRIMARY KEY REFERENCES item(id) ON DELETE CASCADE,
    duration REAL,
    position REAL NOT NULL DEFAULT 0,
    -- When the position was saved (seconds since the epoch).
    at       INTEGER NOT NULL DEFAULT 0,
    -- 1 once a book was read to its end.
    finished INTEGER NOT NULL DEFAULT 0
);
-- Folders below a source where another drive was mounted when its files were
-- last seen. While it is out, its files are away, not deleted.
CREATE TABLE IF NOT EXISTS drive (
    source_id INTEGER NOT NULL REFERENCES source(id) ON DELETE CASCADE,
    path      BLOB NOT NULL,
    PRIMARY KEY (source_id, path)
);
-- Folders inside one added in private mode that the user added for good. They
-- become sources when that one is forgotten.
CREATE TABLE IF NOT EXISTS kept_folder (
    path BLOB PRIMARY KEY
);
-- Seconds watched in each stretch of a video (little-endian f32s).
CREATE TABLE IF NOT EXISTS heat (
    item_id INTEGER PRIMARY KEY REFERENCES item(id) ON DELETE CASCADE,
    bins    BLOB NOT NULL
);
-- The A-B loop the user set in a video, in seconds.
CREATE TABLE IF NOT EXISTS ab_loop (
    item_id INTEGER PRIMARY KEY REFERENCES item(id) ON DELETE CASCADE,
    a       REAL NOT NULL,
    b       REAL NOT NULL
);
-- Stars the user gave a file (1 to 5; no row is unrated).
CREATE TABLE IF NOT EXISTS rating (
    item_id INTEGER PRIMARY KEY REFERENCES item(id) ON DELETE CASCADE,
    stars   INTEGER NOT NULL CHECK (stars BETWEEN 1 AND 5)
);
-- When each picture was taken, read once from its Exif (seconds since 1970
-- on the camera's clock; 0: it has no date).
CREATE TABLE IF NOT EXISTS taken (
    item_id INTEGER PRIMARY KEY REFERENCES item(id) ON DELETE CASCADE,
    at      INTEGER NOT NULL
);
-- Width and height of each picture as shown (turned by its Exif), read
-- from its header for the justified grid (0, 0: the header did not say).
CREATE TABLE IF NOT EXISTS shape (
    item_id INTEGER PRIMARY KEY REFERENCES item(id) ON DELETE CASCADE,
    w       INTEGER NOT NULL,
    h       INTEGER NOT NULL
);
-- What the search compares of the prompt and settings an AI image generator
-- wrote into each picture or video (crate::query::Made, empty: it has none).
-- Filled only while prompts are searched.
CREATE TABLE IF NOT EXISTS prompt (
    item_id INTEGER PRIMARY KEY REFERENCES item(id) ON DELETE CASCADE,
    text    TEXT NOT NULL
);
-- Book view per folder or book (rosier_media::book::Layout as bits). A folder
-- without a row is shown one item at a time.
CREATE TABLE IF NOT EXISTS book_layout (
    path BLOB PRIMARY KEY,
    bits INTEGER NOT NULL
);
-- Whether a book's pages show without their margins, where the user said so for
-- that book. The others follow the setting.
CREATE TABLE IF NOT EXISTS book_crop (
    path BLOB PRIMARY KEY,
    crop INTEGER NOT NULL
);
-- Pictures the user turned, in quarter turns clockwise (1 to 3). 4 more is mirrored
-- after that.
CREATE TABLE IF NOT EXISTS turn (
    path    BLOB PRIMARY KEY,
    quarter INTEGER NOT NULL
);
-- Pages of a book the user bookmarked (from 0).
CREATE TABLE IF NOT EXISTS bookmark (
    path BLOB NOT NULL,
    page INTEGER NOT NULL,
    PRIMARY KEY (path, page)
);
-- Pages of a book the user set alone in a spread, shifting the pairs after
-- them, and those to skip (comma separated, from 0); kept for the file of that size and
-- modification time only.
CREATE TABLE IF NOT EXISTS book_shift (
    path  BLOB PRIMARY KEY,
    size     INTEGER NOT NULL,
    mtime    INTEGER NOT NULL,
    mtime_ns INTEGER NOT NULL,
    pages    TEXT NOT NULL
);
-- Colors the user gave folders on Windows and Linux, in the order they
-- were put on (on macOS they are the folders' Finder tags).
CREATE TABLE IF NOT EXISTS folder_color (
    path  BLOB NOT NULL,
    color INTEGER NOT NULL CHECK (color BETWEEN 1 AND 7),
    PRIMARY KEY (path, color)
);
-- Folders and books opened, and when last (milliseconds since 1970).
CREATE TABLE IF NOT EXISTS recent (
    path BLOB PRIMARY KEY,
    at   INTEGER NOT NULL
);
-- Boards, on which pictures lie where the user put them.
CREATE TABLE IF NOT EXISTS board (
    id     INTEGER PRIMARY KEY AUTOINCREMENT,
    name   TEXT NOT NULL,
    -- When it was shown last (milliseconds since 1970).
    used   INTEGER NOT NULL,
    x      REAL NOT NULL DEFAULT 0,
    y      REAL NOT NULL DEFAULT 0,
    zoom   REAL NOT NULL DEFAULT 1,
    locked INTEGER NOT NULL DEFAULT 0
);
-- What lies on each, `z` from the back to the front. A sticky note has no path. The
-- size and time are the file's when it was put there.
CREATE TABLE IF NOT EXISTS board_item (
    board_id INTEGER NOT NULL REFERENCES board(id) ON DELETE CASCADE,
    id       INTEGER NOT NULL,
    z        INTEGER NOT NULL,
    path     BLOB,
    page     INTEGER,
    size     INTEGER,
    mtime    INTEGER,
    mtime_ns INTEGER,
    x        REAL NOT NULL,
    y        REAL NOT NULL,
    w        REAL NOT NULL,
    h        REAL NOT NULL,
    note     TEXT NOT NULL DEFAULT '',
    color    INTEGER NOT NULL DEFAULT 0,
    turn     INTEGER NOT NULL DEFAULT 0,
    gray     INTEGER NOT NULL DEFAULT 0,
    -- The picture a note is stuck on, or 0.
    on_item  INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (board_id, id)
);
-- The user's own tags, by name. One made in private mode goes with the mode, unless
-- a file that stays has it.
CREATE TABLE IF NOT EXISTS tag (
    name    TEXT PRIMARY KEY,
    private INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS item_tag (
    item_id INTEGER NOT NULL REFERENCES item(id) ON DELETE CASCADE,
    tag     TEXT NOT NULL REFERENCES tag(name) ON UPDATE CASCADE ON DELETE CASCADE,
    PRIMARY KEY (item_id, tag)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS item_tag_tag ON item_tag(tag);
-- Searches the user keeps, with the filters for kind and orientation as numbers.
CREATE TABLE IF NOT EXISTS search (
    name        TEXT PRIMARY KEY,
    text        TEXT NOT NULL,
    kind        INTEGER NOT NULL,
    orientation INTEGER NOT NULL,
    used        INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS playlist (
    id      INTEGER PRIMARY KEY,
    name    TEXT NOT NULL UNIQUE,
    created INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS playlist_item (
    playlist_id INTEGER NOT NULL REFERENCES playlist(id) ON DELETE CASCADE,
    item_id     INTEGER NOT NULL REFERENCES item(id) ON DELETE CASCADE,
    position    INTEGER NOT NULL,
    PRIMARY KEY (playlist_id, item_id)
);
-- Deleting an item looks its rows here up by item alone. Without this, a
-- folder taken out read every favorite once per file in it.
CREATE INDEX IF NOT EXISTS playlist_item_item ON playlist_item(item_id);
-- A folder renamed looks each of its files up on the boards.
CREATE INDEX IF NOT EXISTS board_item_path ON board_item(path);
-- Independent of the legacy cleanup marker in user_version.
CREATE TABLE IF NOT EXISTS library (
    one     INTEGER PRIMARY KEY CHECK (one = 1),
    version INTEGER NOT NULL,
    id      BLOB NOT NULL CHECK (length(id) = 16)
);
-- A cleared property retains its counter until the item itself is deleted.
CREATE TABLE IF NOT EXISTS mark_revision (
    item_id INTEGER NOT NULL REFERENCES item(id) ON DELETE CASCADE,
    kind INTEGER NOT NULL CHECK (kind BETWEEN 0 AND 2),
    recorded_ns INTEGER NOT NULL,
    revision INTEGER NOT NULL CHECK (typeof(revision) = 'integer' AND revision > 0),
    PRIMARY KEY (item_id, kind)
) WITHOUT ROWID;

-- Local administration and revocable credentials for the sole remote owner.
CREATE TABLE IF NOT EXISTS server_owner (
    one INTEGER PRIMARY KEY CHECK (one = 1),
    generation BLOB NOT NULL CHECK (length(generation) = 16),
    salt BLOB NOT NULL CHECK (length(salt) = 16),
    password_hash BLOB NOT NULL CHECK (length(password_hash) = 32),
    mfa INTEGER NOT NULL,
    last_step INTEGER NOT NULL DEFAULT -1
);
CREATE TABLE IF NOT EXISTS server_recovery (
    digest BLOB PRIMARY KEY CHECK (length(digest) = 32)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS server_session (
    id TEXT PRIMARY KEY,
    device TEXT NOT NULL,
    access BLOB NOT NULL UNIQUE CHECK (length(access) = 32),
    renewal BLOB UNIQUE CHECK (renewal IS NULL OR length(renewal) = 32),
    created INTEGER NOT NULL,
    touched INTEGER NOT NULL,
    issued INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS server_audit (
    id INTEGER PRIMARY KEY,
    at INTEGER NOT NULL,
    event TEXT NOT NULL
);
