-- Plugins, which the server runs in a sandbox: design/plugins/v1.md.

-- AUTOINCREMENT, so a removed plugin's ID is never given to another.
CREATE TABLE plugins (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    name            TEXT NOT NULL UNIQUE,
    -- The WebAssembly component, so the one data file holds the whole install.
    component       BLOB NOT NULL,
    sha256          TEXT NOT NULL,
    -- What the component's `describe` said, as JSON.
    description     TEXT NOT NULL CHECK (json_valid(description)),
    -- Both are the operator's, with no default.
    memory_bytes    INTEGER NOT NULL CHECK (memory_bytes > 0),
    call_timeout_ms INTEGER NOT NULL CHECK (call_timeout_ms > 0),
    enabled         INTEGER NOT NULL DEFAULT 0 CHECK (enabled IN (0, 1)),
    settings        TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(settings)),
    -- What an install admin granted, as JSON. A new plugin is granted nothing.
    grants          TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(grants)),
    status          TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(status)),
    -- Why it is stopped, or NULL while it runs.
    failure         TEXT,
    failed_at       INTEGER,
    started         INTEGER NOT NULL DEFAULT 0 CHECK (started IN (0, 1)),
    -- Counts the changes an install admin made, so a call made before one records nothing.
    generation      INTEGER NOT NULL DEFAULT 0,
    installed_at    INTEGER NOT NULL
) STRICT;

CREATE TABLE plugin_storage (
    plugin INTEGER NOT NULL REFERENCES plugins (id) ON DELETE CASCADE,
    key    TEXT NOT NULL,
    value  BLOB NOT NULL,
    PRIMARY KEY (plugin, key)
) STRICT;

CREATE TABLE plugin_events (
    id     INTEGER PRIMARY KEY AUTOINCREMENT,
    plugin INTEGER NOT NULL REFERENCES plugins (id) ON DELETE CASCADE,
    body   TEXT NOT NULL
) STRICT;

CREATE INDEX plugin_events_queue ON plugin_events (plugin, id);

-- AUTOINCREMENT, so a timer set again while its call runs is not removed with it.
CREATE TABLE plugin_timers (
    id     INTEGER PRIMARY KEY AUTOINCREMENT,
    plugin INTEGER NOT NULL REFERENCES plugins (id) ON DELETE CASCADE,
    name   TEXT NOT NULL,
    due_at INTEGER NOT NULL,
    UNIQUE (plugin, name)
) STRICT;

-- A plugin makes changes and owns flags, and the configuration file installs plugins and
-- turns them on and off. SQLite cannot change a CHECK, so each table is made again.
CREATE TABLE new_change_log (
    id       INTEGER PRIMARY KEY,
    at       INTEGER NOT NULL,
    key_name TEXT NOT NULL,
    action   TEXT NOT NULL,
    detail   TEXT NOT NULL,
    by_kind  TEXT NOT NULL DEFAULT 'key'
        CHECK (by_kind IN ('key', 'person', 'plugin', 'configuration')),
    by_id    INTEGER,
    project  TEXT NOT NULL DEFAULT 'default'
) STRICT;

INSERT INTO new_change_log (id, at, key_name, action, detail, by_kind, by_id, project)
    SELECT id, at, key_name, action, detail, by_kind, by_id, project FROM change_log;
DROP TABLE change_log;
ALTER TABLE new_change_log RENAME TO change_log;
CREATE INDEX change_log_at ON change_log (at);

CREATE TABLE new_install_log (
    id      INTEGER PRIMARY KEY,
    at      INTEGER NOT NULL,
    by_name TEXT NOT NULL,
    by_kind TEXT NOT NULL CHECK (by_kind IN ('key', 'person', 'configuration')),
    by_id   INTEGER NOT NULL,
    action  TEXT NOT NULL,
    detail  TEXT NOT NULL
) STRICT;

INSERT INTO new_install_log SELECT id, at, by_name, by_kind, by_id, action, detail FROM install_log;
DROP TABLE install_log;
ALTER TABLE new_install_log RENAME TO install_log;

CREATE TABLE new_flag_owners (
    flag     TEXT NOT NULL,
    kind     TEXT NOT NULL CHECK (kind IN ('key', 'person', 'team', 'plugin')),
    owner_id INTEGER NOT NULL,
    project  TEXT NOT NULL DEFAULT 'default',
    PRIMARY KEY (project, flag, kind, owner_id),
    FOREIGN KEY (project, flag) REFERENCES flags (project, name) ON DELETE CASCADE
) STRICT;

INSERT INTO new_flag_owners (flag, kind, owner_id, project)
    SELECT flag, kind, owner_id, project FROM flag_owners;
DROP TABLE flag_owners;
ALTER TABLE new_flag_owners RENAME TO flag_owners;
