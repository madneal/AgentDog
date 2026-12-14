CREATE TABLE IF NOT EXISTS sessions (
    id                 TEXT PRIMARY KEY,
    agent_kind         TEXT NOT NULL,
    project_path       TEXT,
    title              TEXT,
    started_at_ms      INTEGER NOT NULL,
    last_active_at_ms  INTEGER NOT NULL,
    event_count        INTEGER NOT NULL DEFAULT 0,
    alert_count        INTEGER NOT NULL DEFAULT 0,
    input_tokens       INTEGER NOT NULL DEFAULT 0,
    output_tokens      INTEGER NOT NULL DEFAULT 0,
    estimated_cost_usd REAL NOT NULL DEFAULT 0.0
);

CREATE INDEX IF NOT EXISTS idx_sessions_last_active
    ON sessions (last_active_at_ms DESC);

CREATE TABLE IF NOT EXISTS events (
    seq              INTEGER PRIMARY KEY AUTOINCREMENT,
    id               TEXT NOT NULL UNIQUE,
    session_id       TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    trace_id         TEXT,
    parent_event_id  TEXT,
    timestamp_ms     INTEGER NOT NULL,

    source           TEXT NOT NULL,
    agent_kind       TEXT NOT NULL,
    event_kind       TEXT NOT NULL,
    project_path     TEXT,

    tool_name        TEXT,
    target           TEXT,
    risk_level       INTEGER NOT NULL DEFAULT 0,
    decision         TEXT NOT NULL,
    rule_id          TEXT,
    duration_ms      INTEGER,

    summary          TEXT NOT NULL,
    payload_json     TEXT NOT NULL,
    search_text      TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_events_session_ts
    ON events (session_id, timestamp_ms ASC, seq ASC);

CREATE INDEX IF NOT EXISTS idx_events_risk_ts
    ON events (risk_level DESC, timestamp_ms DESC)
    WHERE risk_level >= 2;

CREATE INDEX IF NOT EXISTS idx_events_kind_ts
    ON events (event_kind, timestamp_ms DESC);

CREATE VIRTUAL TABLE IF NOT EXISTS events_fts USING fts5 (
    summary,
    tool_name,
    target,
    search_text,
    content = 'events',
    content_rowid = 'seq',
    tokenize = 'trigram'
);

CREATE TRIGGER IF NOT EXISTS trg_events_ai AFTER INSERT ON events BEGIN
    INSERT INTO events_fts(rowid, summary, tool_name, target, search_text)
    VALUES (new.seq, new.summary, new.tool_name, new.target, new.search_text);
END;

CREATE TRIGGER IF NOT EXISTS trg_events_ad AFTER DELETE ON events BEGIN
    INSERT INTO events_fts(events_fts, rowid, summary, tool_name, target, search_text)
    VALUES ('delete', old.seq, old.summary, old.tool_name, old.target, old.search_text);
END;

CREATE TRIGGER IF NOT EXISTS trg_events_au AFTER UPDATE ON events BEGIN
    INSERT INTO events_fts(events_fts, rowid, summary, tool_name, target, search_text)
    VALUES ('delete', old.seq, old.summary, old.tool_name, old.target, old.search_text);
    INSERT INTO events_fts(rowid, summary, tool_name, target, search_text)
    VALUES (new.seq, new.summary, new.tool_name, new.target, new.search_text);
END;

CREATE TABLE IF NOT EXISTS file_offsets (
    file_path     TEXT PRIMARY KEY,
    inode         INTEGER,
    byte_offset   INTEGER NOT NULL DEFAULT 0,
    updated_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS policy_rules (
    id            TEXT PRIMARY KEY,
    name          TEXT NOT NULL,
    enabled       INTEGER NOT NULL DEFAULT 1,
    risk_level    INTEGER NOT NULL,
    action        TEXT NOT NULL,
    target_kind   TEXT NOT NULL,
    pattern_type  TEXT NOT NULL,
    pattern       TEXT NOT NULL,
    scope_project TEXT,
    updated_at_ms INTEGER NOT NULL
);
