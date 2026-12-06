ALTER TABLE sessions ADD COLUMN kind TEXT NOT NULL DEFAULT 'web'
    CHECK (kind IN ('web', 'native'));

CREATE TABLE native_requests (
    id_hash TEXT PRIMARY KEY,
    challenge TEXT NOT NULL,
    platform TEXT NOT NULL CHECK (platform IN ('android', 'windows')),
    user_id TEXT REFERENCES users(id),
    expires_at INTEGER NOT NULL
);
CREATE INDEX native_requests_expiry ON native_requests(expires_at);
