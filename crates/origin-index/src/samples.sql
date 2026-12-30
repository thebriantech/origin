-- Additive migration. Existing index rows and their IDs stay intact.
CREATE TABLE sample_runs (
    asset_id INTEGER PRIMARY KEY REFERENCES assets(id) ON DELETE CASCADE,
    digest TEXT NOT NULL,
    policy TEXT NOT NULL,
    decoded INTEGER NOT NULL
);
CREATE TABLE samples (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    asset_id INTEGER NOT NULL REFERENCES sample_runs(asset_id) ON DELETE CASCADE,
    pts_us INTEGER NOT NULL,
    reason TEXT NOT NULL,
    dhash TEXT NOT NULL,
    jpeg BLOB,
    UNIQUE(asset_id, pts_us)
);
CREATE INDEX cached ON samples(id) WHERE jpeg IS NOT NULL;
CREATE TRIGGER invalidate_samples AFTER UPDATE OF sha256 ON assets
WHEN NEW.state='ready'
BEGIN
    DELETE FROM sample_runs WHERE asset_id=NEW.id AND digest<>NEW.sha256;
END;
PRAGMA user_version=2;
