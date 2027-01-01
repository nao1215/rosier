-- Frozen from src/db.rs at v0.27.0, including the columns added on first open.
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
    missing   INTEGER NOT NULL DEFAULT 0,
    mtime_ns  INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS item_source ON item(source_id);
CREATE TABLE IF NOT EXISTS last_gone (
    one INTEGER PRIMARY KEY CHECK (one = 1),
    id  INTEGER NOT NULL
);
CREATE TRIGGER IF NOT EXISTS item_gone AFTER DELETE ON item BEGIN
    INSERT INTO last_gone (one, id) VALUES (1, OLD.id)
        ON CONFLICT(one) DO UPDATE SET id = MAX(id, excluded.id);
END;
CREATE TABLE IF NOT EXISTS case_renames (
    one INTEGER PRIMARY KEY CHECK (one = 1),
    n   INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS excluded (
    path BLOB PRIMARY KEY
);
CREATE TABLE IF NOT EXISTS hidden_item (
    item_id INTEGER PRIMARY KEY REFERENCES item(id) ON DELETE CASCADE
);
CREATE TABLE IF NOT EXISTS watch (
    item_id  INTEGER PRIMARY KEY REFERENCES item(id) ON DELETE CASCADE,
    duration REAL,
    position REAL NOT NULL DEFAULT 0,
    at       INTEGER NOT NULL DEFAULT 0,
    finished INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS drive (
    source_id INTEGER NOT NULL REFERENCES source(id) ON DELETE CASCADE,
    path      BLOB NOT NULL,
    PRIMARY KEY (source_id, path)
);
CREATE TABLE IF NOT EXISTS kept_folder (
    path BLOB PRIMARY KEY
);
CREATE TABLE IF NOT EXISTS heat (
    item_id INTEGER PRIMARY KEY REFERENCES item(id) ON DELETE CASCADE,
    bins    BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS ab_loop (
    item_id INTEGER PRIMARY KEY REFERENCES item(id) ON DELETE CASCADE,
    a       REAL NOT NULL,
    b       REAL NOT NULL
);
CREATE TABLE IF NOT EXISTS rating (
    item_id INTEGER PRIMARY KEY REFERENCES item(id) ON DELETE CASCADE,
    stars   INTEGER NOT NULL CHECK (stars BETWEEN 1 AND 5)
);
CREATE TABLE IF NOT EXISTS taken (
    item_id INTEGER PRIMARY KEY REFERENCES item(id) ON DELETE CASCADE,
    at      INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS shape (
    item_id INTEGER PRIMARY KEY REFERENCES item(id) ON DELETE CASCADE,
    w       INTEGER NOT NULL,
    h       INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS prompt (
    item_id INTEGER PRIMARY KEY REFERENCES item(id) ON DELETE CASCADE,
    text    TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS book_layout (
    path BLOB PRIMARY KEY,
    bits INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS book_crop (
    path BLOB PRIMARY KEY,
    crop INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS turn (
    path    BLOB PRIMARY KEY,
    quarter INTEGER NOT NULL
);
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
CREATE TABLE IF NOT EXISTS folder_color (
    path  BLOB NOT NULL,
    color INTEGER NOT NULL CHECK (color BETWEEN 1 AND 7),
    PRIMARY KEY (path, color)
);
CREATE TABLE IF NOT EXISTS recent (
    path BLOB PRIMARY KEY,
    at   INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS board (
    id     INTEGER PRIMARY KEY AUTOINCREMENT,
    name   TEXT NOT NULL,
    used   INTEGER NOT NULL,
    x      REAL NOT NULL DEFAULT 0,
    y      REAL NOT NULL DEFAULT 0,
    zoom   REAL NOT NULL DEFAULT 1,
    locked INTEGER NOT NULL DEFAULT 0
);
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
    on_item  INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (board_id, id)
);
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
CREATE INDEX IF NOT EXISTS playlist_item_item ON playlist_item(item_id);
CREATE INDEX IF NOT EXISTS board_item_path ON board_item(path);
ALTER TABLE source ADD COLUMN mounted INTEGER NOT NULL DEFAULT 0;
ALTER TABLE source ADD COLUMN private INTEGER NOT NULL DEFAULT 0;
PRAGMA user_version = 4;
