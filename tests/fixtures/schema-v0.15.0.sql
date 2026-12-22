PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;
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
    at       INTEGER NOT NULL DEFAULT 0
);
-- Seconds watched in each stretch of a video (little-endian f32s).
CREATE TABLE IF NOT EXISTS heat (
    item_id INTEGER PRIMARY KEY REFERENCES item(id) ON DELETE CASCADE,
    bins    BLOB NOT NULL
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
-- Book view per folder or book (crate::book::Layout as bits). A folder
-- without a row is shown one item at a time.
CREATE TABLE IF NOT EXISTS book_layout (
    path BLOB PRIMARY KEY,
    bits INTEGER NOT NULL
);
-- Pages of a book the user set alone in a spread, shifting the pairs after
-- them (comma separated, from 0); kept for the file of that size and
-- modification time only.
-- Pictures the user turned, in quarter turns clockwise (1 to 3).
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
