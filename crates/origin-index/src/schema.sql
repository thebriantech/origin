CREATE TABLE roots (
    id INTEGER PRIMARY KEY,
    path TEXT NOT NULL UNIQUE,
    identity TEXT NOT NULL
);

-- Each row is a location and its durable unit of work. Only ready rows
-- can be used for retrieval. Missing locations retain their last metadata.
CREATE TABLE assets (
    id INTEGER PRIMARY KEY,
    root_id INTEGER NOT NULL REFERENCES roots(id),
    relative_path TEXT NOT NULL,
    bytes INTEGER NOT NULL,
    modified_ns TEXT NOT NULL,
    state TEXT NOT NULL CHECK(state IN ('pending','ready','failed','missing')),
    sha256 TEXT,
    metadata TEXT,
    error TEXT,
    UNIQUE(root_id, relative_path),
    CHECK(state != 'ready' OR (sha256 IS NOT NULL AND metadata IS NOT NULL))
);
CREATE INDEX queue ON assets(root_id, state, id);
CREATE INDEX content ON assets(sha256) WHERE state='ready';
PRAGMA application_id = 0x4f524947;
PRAGMA user_version = 1;
