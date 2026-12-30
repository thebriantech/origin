-- NULL sample denotes a still. Replacing a sample set invalidates its vectors.
CREATE TABLE visual_vectors (
    asset_id INTEGER NOT NULL REFERENCES assets(id) ON DELETE CASCADE,
    sample_id INTEGER REFERENCES samples(id) ON DELETE CASCADE,
    digest TEXT NOT NULL,
    model TEXT NOT NULL,
    vector BLOB NOT NULL CHECK(length(vector)>0 AND length(vector)%4=0)
);
CREATE UNIQUE INDEX visual_lookup ON visual_vectors(model,asset_id,ifnull(sample_id,0));
CREATE INDEX visual_sample ON visual_vectors(sample_id) WHERE sample_id IS NOT NULL;
CREATE INDEX visual_asset ON visual_vectors(asset_id);
CREATE TRIGGER invalidate_visual AFTER UPDATE OF sha256 ON assets
WHEN NEW.state='ready'
BEGIN
    DELETE FROM visual_vectors WHERE asset_id=NEW.id AND digest<>NEW.sha256;
END;
PRAGMA user_version=3;
