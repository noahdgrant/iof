-- The tables of the server design, "State and data".
-- Released migrations are never edited. A change to the schema is a new file.
-- Times are Unix milliseconds. Lists that are read and written whole are JSON text.

CREATE TABLE flags (
    name        TEXT PRIMARY KEY NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    created_at  INTEGER NOT NULL
) STRICT;

-- One row per limit. A flag with no firmware rows has no firmware limit, and the same
-- holds for hardware.
CREATE TABLE flag_limits (
    id        INTEGER PRIMARY KEY,
    flag      TEXT NOT NULL REFERENCES flags (name) ON DELETE CASCADE,
    kind      TEXT NOT NULL CHECK (kind IN ('firmware_exact', 'firmware_range', 'hardware')),
    -- The exact firmware version, or the hardware revision.
    value     TEXT,
    -- Inclusive ends of a range, as major.minor.patch. NULL leaves that end open.
    range_min TEXT,
    range_max TEXT,
    CHECK ((kind = 'firmware_range') = (value IS NULL)),
    CHECK (kind = 'firmware_range' OR (range_min IS NULL AND range_max IS NULL))
) STRICT;

CREATE INDEX flag_limits_flag ON flag_limits (flag);

-- A setting that is unset has no row. The scope ID is empty for all devices, otherwise
-- a group name or a device ID.
CREATE TABLE settings (
    flag     TEXT NOT NULL REFERENCES flags (name) ON DELETE CASCADE,
    scope    TEXT NOT NULL CHECK (scope IN ('all', 'group', 'device')),
    scope_id TEXT NOT NULL,
    value    TEXT NOT NULL CHECK (value IN ('on', 'off')),
    PRIMARY KEY (flag, scope, scope_id),
    CHECK ((scope = 'all') = (scope_id = ''))
) STRICT;

CREATE TABLE kills (
    flag      TEXT PRIMARY KEY NOT NULL REFERENCES flags (name) ON DELETE CASCADE,
    killed_by TEXT NOT NULL,
    killed_at INTEGER NOT NULL
) STRICT;

CREATE TABLE groups (
    name       TEXT PRIMARY KEY NOT NULL,
    created_at INTEGER NOT NULL
) STRICT;

-- A member is a device ID, which need not have checked in yet.
CREATE TABLE group_devices (
    group_name TEXT NOT NULL REFERENCES groups (name) ON DELETE CASCADE,
    device_id  TEXT NOT NULL,
    PRIMARY KEY (group_name, device_id)
) STRICT;

CREATE INDEX group_devices_device ON group_devices (device_id);

-- What a device last reported is NULL until its first report that carries it.
CREATE TABLE devices (
    id                    TEXT PRIMARY KEY NOT NULL,
    first_check_in        INTEGER NOT NULL,
    last_check_in         INTEGER NOT NULL,
    firmware_version      TEXT,
    hardware_revision     TEXT,
    protocol_major        INTEGER,
    protocol_minor        INTEGER,
    -- JSON array of the key IDs the firmware holds.
    key_ids               TEXT CHECK (key_ids IS NULL OR json_valid(key_ids)),
    report_sequence       INTEGER,
    held_set              INTEGER,
    -- JSON array of [name, restart] pairs, as the full report carries them.
    declared_flags        TEXT CHECK (declared_flags IS NULL OR json_valid(declared_flags)),
    full_report_requested INTEGER NOT NULL DEFAULT 0 CHECK (full_report_requested IN (0, 1)),
    CHECK ((protocol_major IS NULL) = (protocol_minor IS NULL))
) STRICT;

-- The flag has no reference to flags: a device can report a flag IoF has none for.
CREATE TABLE device_flags (
    device_id           TEXT NOT NULL REFERENCES devices (id) ON DELETE CASCADE,
    flag                TEXT NOT NULL,
    state               TEXT NOT NULL CHECK (state IN ('off', 'on_trial', 'confirmed', 'reverted')),
    waiting_for_restart INTEGER NOT NULL DEFAULT 0 CHECK (waiting_for_restart IN (0, 1)),
    revert_reason       TEXT CHECK (revert_reason IN ('reset', 'failure', 'lost_contact')),
    revert_number       INTEGER,
    PRIMARY KEY (device_id, flag)
) STRICT;

-- A retry clears one revert, named by the device's revert number.
CREATE TABLE retries (
    device_id     TEXT NOT NULL REFERENCES devices (id) ON DELETE CASCADE,
    flag          TEXT NOT NULL REFERENCES flags (name) ON DELETE CASCADE,
    revert_number INTEGER NOT NULL,
    requested_by  TEXT NOT NULL,
    requested_at  INTEGER NOT NULL,
    PRIMARY KEY (device_id, flag)
) STRICT;

CREATE TABLE device_sets (
    device_id      TEXT PRIMARY KEY NOT NULL REFERENCES devices (id) ON DELETE CASCADE,
    number         INTEGER NOT NULL,
    content_hash   BLOB NOT NULL,
    bytes          BLOB NOT NULL,
    key_id         INTEGER NOT NULL,
    refusal_reason TEXT CHECK (refusal_reason IN ('signature', 'device', 'older', 'too_large', 'version', 'malformed'))
) STRICT;

-- Only the SHA-256 fingerprint of a key is stored, never the key.
CREATE TABLE api_keys (
    id          INTEGER PRIMARY KEY,
    name        TEXT NOT NULL,
    kind        TEXT NOT NULL CHECK (kind IN ('operator', 'connector')),
    fingerprint BLOB NOT NULL UNIQUE CHECK (length(fingerprint) = 32),
    created_by  TEXT NOT NULL,
    created_at  INTEGER NOT NULL,
    revoked_at  INTEGER
) STRICT;

CREATE TABLE change_log (
    id       INTEGER PRIMARY KEY,
    at       INTEGER NOT NULL,
    key_name TEXT NOT NULL,
    action   TEXT NOT NULL,
    detail   TEXT NOT NULL
) STRICT;

CREATE INDEX change_log_at ON change_log (at);

-- One row.
CREATE TABLE meta (
    id              INTEGER PRIMARY KEY CHECK (id = 1),
    last_set_number INTEGER NOT NULL
) STRICT;

INSERT INTO meta (id, last_set_number) VALUES (1, 0);
