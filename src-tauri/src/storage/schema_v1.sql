CREATE TABLE account_connections (
    id BLOB PRIMARY KEY,
    encrypted BLOB
) STRICT;

CREATE TABLE accounts (
    id BLOB PRIMARY KEY,
    position INTEGER NOT NULL,
    game TEXT NOT NULL,
    uid TEXT NOT NULL,
    server TEXT NOT NULL,
    server_name TEXT NOT NULL,
    name TEXT NOT NULL,
    level INTEGER,
    source TEXT NOT NULL,
    followed INTEGER NOT NULL,
    memo TEXT NOT NULL,
    hidden INTEGER NOT NULL,
    connection_id BLOB REFERENCES account_connections(id),
    profile_at INTEGER NOT NULL,
    notes_at INTEGER,
    issue TEXT
) STRICT;

CREATE INDEX accounts_by_connection ON accounts(connection_id);

CREATE TABLE account_notes (
    account_id BLOB PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE,
    full_at INTEGER,
    assignments_ready INTEGER,
    reserve_stamina INTEGER,
    reserve_full INTEGER
) STRICT;

CREATE TABLE account_meters (
    account_id BLOB NOT NULL REFERENCES account_notes(account_id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    current INTEGER NOT NULL,
    maximum INTEGER NOT NULL,
    PRIMARY KEY (account_id, kind)
) STRICT;

CREATE TABLE gacha_archives (
    id INTEGER PRIMARY KEY,
    game TEXT NOT NULL,
    uid TEXT NOT NULL,
    UNIQUE (game, uid)
) STRICT;

CREATE TABLE gacha_pulls (
    archive_id INTEGER NOT NULL REFERENCES gacha_archives(id) ON DELETE CASCADE,
    record_id TEXT NOT NULL,
    pool TEXT NOT NULL,
    name TEXT NOT NULL,
    rank INTEGER,
    pulled_at TEXT NOT NULL,
    PRIMARY KEY (archive_id, record_id)
) STRICT;

CREATE INDEX gacha_pulls_by_time
    ON gacha_pulls(archive_id, pulled_at DESC, length(CAST(record_id AS BLOB)) DESC, record_id DESC);

CREATE INDEX gacha_pulls_by_pool
    ON gacha_pulls(archive_id, pool, pulled_at DESC, length(CAST(record_id AS BLOB)) DESC, record_id DESC);

CREATE TABLE launcher_paths (
    tool TEXT PRIMARY KEY,
    path TEXT NOT NULL
) STRICT;
