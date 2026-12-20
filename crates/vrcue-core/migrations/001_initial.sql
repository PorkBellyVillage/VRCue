CREATE TABLE config (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
CREATE TABLE media (
    id TEXT PRIMARY KEY,
    record TEXT NOT NULL
);
CREATE TABLE plays (
    ts INTEGER NOT NULL,
    hit INTEGER NOT NULL CHECK (hit IN (0, 1)),
    kind TEXT NOT NULL
);
CREATE INDEX plays_by_time ON plays(ts);
