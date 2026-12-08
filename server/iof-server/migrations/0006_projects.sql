-- Projects, so one install serves independent products: design/projects/v1.md.
--
-- Every row a project owns names it, and each key and foreign key begins with it, so a row
-- of one project can't hang off a row of another. What was here before moves into the
-- default project.

CREATE TABLE projects (
    name       TEXT PRIMARY KEY NOT NULL,
    created_at INTEGER NOT NULL
) STRICT;

INSERT INTO projects (name, created_at) VALUES ('default', 0);

-- SQLite cannot change a primary key, so each table is made again beside the old one,
-- parents first, then the old ones are dropped, children first, and the new ones renamed.
-- A rename carries the references to the table with it.

CREATE TABLE new_flags (
    name        TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    created_at  INTEGER NOT NULL,
    project     TEXT NOT NULL DEFAULT 'default' REFERENCES projects (name),
    PRIMARY KEY (project, name)
) STRICT;

CREATE TABLE new_flag_limits (
    id        INTEGER PRIMARY KEY,
    flag      TEXT NOT NULL,
    kind      TEXT NOT NULL CHECK (kind IN ('firmware_exact', 'firmware_range', 'hardware')),
    value     TEXT,
    range_min TEXT,
    range_max TEXT,
    project   TEXT NOT NULL DEFAULT 'default',
    FOREIGN KEY (project, flag) REFERENCES new_flags (project, name) ON DELETE CASCADE,
    CHECK ((kind = 'firmware_range') = (value IS NULL)),
    CHECK (kind = 'firmware_range' OR (range_min IS NULL AND range_max IS NULL))
) STRICT;

CREATE TABLE new_settings (
    flag     TEXT NOT NULL,
    scope    TEXT NOT NULL CHECK (scope IN ('all', 'group', 'device')),
    scope_id TEXT NOT NULL,
    value    TEXT NOT NULL CHECK (value IN ('on', 'off')),
    project  TEXT NOT NULL DEFAULT 'default',
    PRIMARY KEY (project, flag, scope, scope_id),
    FOREIGN KEY (project, flag) REFERENCES new_flags (project, name) ON DELETE CASCADE,
    CHECK ((scope = 'all') = (scope_id = ''))
) STRICT;

CREATE TABLE new_kills (
    flag      TEXT NOT NULL,
    killed_by TEXT NOT NULL,
    killed_at INTEGER NOT NULL,
    project   TEXT NOT NULL DEFAULT 'default',
    PRIMARY KEY (project, flag),
    FOREIGN KEY (project, flag) REFERENCES new_flags (project, name) ON DELETE CASCADE
) STRICT;

CREATE TABLE new_groups (
    name       TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    project    TEXT NOT NULL DEFAULT 'default' REFERENCES projects (name),
    PRIMARY KEY (project, name)
) STRICT;

CREATE TABLE new_group_devices (
    group_name TEXT NOT NULL,
    device_id  TEXT NOT NULL,
    project    TEXT NOT NULL DEFAULT 'default',
    PRIMARY KEY (project, group_name, device_id),
    FOREIGN KEY (project, group_name) REFERENCES new_groups (project, name) ON DELETE CASCADE
) STRICT;

CREATE TABLE new_devices (
    id                    TEXT NOT NULL,
    first_check_in        INTEGER NOT NULL,
    last_check_in         INTEGER NOT NULL,
    firmware_version      TEXT,
    hardware_revision     TEXT,
    protocol_major        INTEGER,
    protocol_minor        INTEGER,
    key_ids               TEXT CHECK (key_ids IS NULL OR json_valid(key_ids)),
    report_sequence       INTEGER,
    held_set              INTEGER,
    declared_flags        TEXT CHECK (declared_flags IS NULL OR json_valid(declared_flags)),
    full_report_requested INTEGER NOT NULL DEFAULT 0 CHECK (full_report_requested IN (0, 1)),
    project               TEXT NOT NULL DEFAULT 'default' REFERENCES projects (name),
    PRIMARY KEY (project, id),
    CHECK ((protocol_major IS NULL) = (protocol_minor IS NULL))
) STRICT;

CREATE TABLE new_device_flags (
    device_id           TEXT NOT NULL,
    flag                TEXT NOT NULL,
    state               TEXT NOT NULL CHECK (state IN ('off', 'on_trial', 'confirmed', 'reverted')),
    waiting_for_restart INTEGER NOT NULL DEFAULT 0 CHECK (waiting_for_restart IN (0, 1)),
    revert_reason       TEXT CHECK (revert_reason IN ('reset', 'failure', 'lost_contact')),
    revert_number       INTEGER,
    project             TEXT NOT NULL DEFAULT 'default',
    PRIMARY KEY (project, device_id, flag),
    FOREIGN KEY (project, device_id) REFERENCES new_devices (project, id) ON DELETE CASCADE
) STRICT;

CREATE TABLE new_retries (
    device_id     TEXT NOT NULL,
    flag          TEXT NOT NULL,
    revert_number INTEGER NOT NULL,
    requested_by  TEXT NOT NULL,
    requested_at  INTEGER NOT NULL,
    project       TEXT NOT NULL DEFAULT 'default',
    PRIMARY KEY (project, device_id, flag),
    FOREIGN KEY (project, device_id) REFERENCES new_devices (project, id) ON DELETE CASCADE,
    FOREIGN KEY (project, flag) REFERENCES new_flags (project, name) ON DELETE CASCADE
) STRICT;

CREATE TABLE new_device_sets (
    device_id      TEXT NOT NULL,
    number         INTEGER NOT NULL,
    content_hash   BLOB NOT NULL,
    bytes          BLOB NOT NULL,
    key_id         INTEGER NOT NULL,
    refusal_reason TEXT CHECK (refusal_reason IN ('signature', 'device', 'older', 'too_large', 'version', 'malformed')),
    project        TEXT NOT NULL DEFAULT 'default',
    PRIMARY KEY (project, device_id),
    FOREIGN KEY (project, device_id) REFERENCES new_devices (project, id) ON DELETE CASCADE
) STRICT;

CREATE TABLE new_roles (
    name        TEXT NOT NULL,
    permissions TEXT NOT NULL CHECK (json_valid(permissions) AND json_type(permissions) = 'array'),
    created_at  INTEGER NOT NULL,
    project     TEXT NOT NULL DEFAULT 'default' REFERENCES projects (name),
    PRIMARY KEY (project, name)
) STRICT;

CREATE TABLE new_teams (
    id             INTEGER PRIMARY KEY AUTOINCREMENT,
    name           TEXT NOT NULL,
    provider_group TEXT,
    created_at     INTEGER NOT NULL,
    project        TEXT NOT NULL DEFAULT 'default' REFERENCES projects (name),
    UNIQUE (project, name)
) STRICT;

CREATE TABLE new_team_members (
    team_id       INTEGER NOT NULL REFERENCES new_teams (id) ON DELETE CASCADE,
    kind          TEXT NOT NULL CHECK (kind IN ('key', 'person')),
    member_id     INTEGER NOT NULL,
    by_hand       INTEGER NOT NULL CHECK (by_hand IN (0, 1)),
    from_provider INTEGER NOT NULL CHECK (from_provider IN (0, 1)),
    PRIMARY KEY (team_id, kind, member_id),
    CHECK (by_hand = 1 OR from_provider = 1)
) STRICT;

CREATE TABLE new_flag_owners (
    flag     TEXT NOT NULL,
    kind     TEXT NOT NULL CHECK (kind IN ('key', 'person', 'team')),
    owner_id INTEGER NOT NULL,
    project  TEXT NOT NULL DEFAULT 'default',
    PRIMARY KEY (project, flag, kind, owner_id),
    FOREIGN KEY (project, flag) REFERENCES new_flags (project, name) ON DELETE CASCADE
) STRICT;

INSERT INTO new_flags (name, description, created_at)
    SELECT name, description, created_at FROM flags;
INSERT INTO new_flag_limits (id, flag, kind, value, range_min, range_max)
    SELECT id, flag, kind, value, range_min, range_max FROM flag_limits;
INSERT INTO new_settings (flag, scope, scope_id, value)
    SELECT flag, scope, scope_id, value FROM settings;
INSERT INTO new_kills (flag, killed_by, killed_at)
    SELECT flag, killed_by, killed_at FROM kills;
INSERT INTO new_groups (name, created_at) SELECT name, created_at FROM groups;
INSERT INTO new_group_devices (group_name, device_id)
    SELECT group_name, device_id FROM group_devices;
INSERT INTO new_devices (id, first_check_in, last_check_in, firmware_version,
        hardware_revision, protocol_major, protocol_minor, key_ids, report_sequence, held_set,
        declared_flags, full_report_requested)
    SELECT id, first_check_in, last_check_in, firmware_version, hardware_revision,
        protocol_major, protocol_minor, key_ids, report_sequence, held_set, declared_flags,
        full_report_requested FROM devices;
INSERT INTO new_device_flags (device_id, flag, state, waiting_for_restart, revert_reason,
        revert_number)
    SELECT device_id, flag, state, waiting_for_restart, revert_reason, revert_number
    FROM device_flags;
INSERT INTO new_retries (device_id, flag, revert_number, requested_by, requested_at)
    SELECT device_id, flag, revert_number, requested_by, requested_at FROM retries;
INSERT INTO new_device_sets (device_id, number, content_hash, bytes, key_id, refusal_reason)
    SELECT device_id, number, content_hash, bytes, key_id, refusal_reason FROM device_sets;
INSERT INTO new_roles (name, permissions, created_at)
    SELECT name, permissions, created_at FROM roles;
INSERT INTO new_teams (id, name, provider_group, created_at)
    SELECT id, name, provider_group, created_at FROM teams;
-- A deleted team's ID is never given to another, so the highest one given carries over.
DELETE FROM sqlite_sequence WHERE name = 'new_teams';
INSERT INTO sqlite_sequence (name, seq)
    SELECT 'new_teams', seq FROM sqlite_sequence WHERE name = 'teams';
INSERT INTO new_team_members (team_id, kind, member_id, by_hand, from_provider)
    SELECT team_id, kind, member_id, by_hand, from_provider FROM team_members;
INSERT INTO new_flag_owners (flag, kind, owner_id) SELECT flag, kind, owner_id FROM flag_owners;

DROP TABLE flag_limits;
DROP TABLE settings;
DROP TABLE kills;
DROP TABLE flag_owners;
DROP TABLE retries;
DROP TABLE device_flags;
DROP TABLE device_sets;
DROP TABLE group_devices;
DROP TABLE team_members;
DROP TABLE flags;
DROP TABLE devices;
DROP TABLE groups;
DROP TABLE teams;
DROP TABLE roles;

ALTER TABLE new_flags RENAME TO flags;
ALTER TABLE new_flag_limits RENAME TO flag_limits;
ALTER TABLE new_settings RENAME TO settings;
ALTER TABLE new_kills RENAME TO kills;
ALTER TABLE new_groups RENAME TO groups;
ALTER TABLE new_group_devices RENAME TO group_devices;
ALTER TABLE new_devices RENAME TO devices;
ALTER TABLE new_device_flags RENAME TO device_flags;
ALTER TABLE new_retries RENAME TO retries;
ALTER TABLE new_device_sets RENAME TO device_sets;
ALTER TABLE new_roles RENAME TO roles;
ALTER TABLE new_teams RENAME TO teams;
ALTER TABLE new_team_members RENAME TO team_members;
ALTER TABLE new_flag_owners RENAME TO flag_owners;

CREATE INDEX flag_limits_flag ON flag_limits (project, flag);
CREATE INDEX group_devices_device ON group_devices (project, device_id);
CREATE INDEX team_members_member ON team_members (kind, member_id);

ALTER TABLE change_log ADD COLUMN project TEXT NOT NULL DEFAULT 'default';

-- A key belongs to a project. An install admin key (IOF-239) is an operator key with
-- install_admin set; it acts in every project and its project is the default one.
ALTER TABLE api_keys ADD COLUMN project TEXT NOT NULL DEFAULT 'default';
ALTER TABLE api_keys ADD COLUMN install_admin INTEGER NOT NULL DEFAULT 0
    CHECK (install_admin = 0 OR (install_admin = 1 AND kind = 'operator'));

DROP INDEX api_keys_live_name;
CREATE UNIQUE INDEX api_keys_live_name ON api_keys (project, name) WHERE revoked_at IS NULL;

-- An admin key with no limits could do everything the install had, so it still can.
UPDATE api_keys SET install_admin = 1
    WHERE kind = 'operator' AND role = 'admin' AND groups IS NULL AND own_flags = 0
        AND revoked_at IS NULL;

ALTER TABLE people ADD COLUMN install_admin INTEGER NOT NULL DEFAULT 0
    CHECK (install_admin IN (0, 1));

-- A person's role and limits in one project (IOF-193). A person with no row for a project
-- has no role in it. access_from says who sets the access in that project. With no row,
-- the identity provider does, except in the default project, where people.access_from says.
CREATE TABLE person_access (
    person      INTEGER NOT NULL REFERENCES people (id) ON DELETE CASCADE,
    project     TEXT NOT NULL,
    role        TEXT,
    groups      TEXT
        CHECK (groups IS NULL OR (json_valid(groups) AND json_type(groups) = 'array' AND json_array_length(groups) > 0)),
    own_flags   INTEGER NOT NULL DEFAULT 0 CHECK (own_flags IN (0, 1)),
    access_from TEXT NOT NULL CHECK (access_from IN ('iof', 'provider')),
    PRIMARY KEY (person, project)
) STRICT;

INSERT INTO person_access (person, project, role, groups, own_flags, access_from)
    SELECT id, 'default', role, groups, own_flags, access_from FROM people;

-- Only an install admin makes an install admin, so an admin whose role the identity
-- provider gives does not become one by itself: leaving the provider's group would not
-- take it back.
UPDATE people SET install_admin = 1
    WHERE role = 'admin' AND groups IS NULL AND own_flags = 0 AND access_from = 'iof';

ALTER TABLE people DROP COLUMN role;
ALTER TABLE people DROP COLUMN groups;
ALTER TABLE people DROP COLUMN own_flags;

-- Changes to the install itself (IOF-232), which only install admins read.
CREATE TABLE install_log (
    id      INTEGER PRIMARY KEY,
    at      INTEGER NOT NULL,
    by_name TEXT NOT NULL,
    by_kind TEXT NOT NULL CHECK (by_kind IN ('key', 'person')),
    by_id   INTEGER NOT NULL,
    action  TEXT NOT NULL,
    detail  TEXT NOT NULL
) STRICT;
