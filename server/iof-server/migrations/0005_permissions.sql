-- Roles made of permissions, flag owners and teams: design/roles/v1.1.md.

-- Custom roles. The built-in roles, viewer, operator and admin, are the server's own and
-- have no row.
CREATE TABLE roles (
    name        TEXT PRIMARY KEY NOT NULL,
    -- JSON array of permission names, sorted and without repeats.
    permissions TEXT NOT NULL CHECK (json_valid(permissions) AND json_type(permissions) = 'array'),
    created_at  INTEGER NOT NULL
) STRICT;

-- A key's and a person's role is now any role's name, so the columns lose their CHECK of
-- the three built-in ones. SQLite cannot drop a constraint, so each column is replaced.
ALTER TABLE api_keys ADD COLUMN role_name TEXT;
UPDATE api_keys SET role_name = role;
ALTER TABLE api_keys DROP COLUMN role;
ALTER TABLE api_keys RENAME COLUMN role_name TO role;

ALTER TABLE people ADD COLUMN role_name TEXT;
UPDATE people SET role_name = role;
ALTER TABLE people DROP COLUMN role;
ALTER TABLE people RENAME COLUMN role_name TO role;

-- 1 when the key or person changes only the flags it owns, 0 for every flag.
ALTER TABLE api_keys ADD COLUMN own_flags INTEGER NOT NULL DEFAULT 0 CHECK (own_flags IN (0, 1));
ALTER TABLE people ADD COLUMN own_flags INTEGER NOT NULL DEFAULT 0 CHECK (own_flags IN (0, 1));

-- AUTOINCREMENT, so a deleted team's ID is never given to another.
CREATE TABLE teams (
    id             INTEGER PRIMARY KEY AUTOINCREMENT,
    name           TEXT NOT NULL UNIQUE,
    -- The identity provider's group whose people join at sign-in, if the team is linked.
    provider_group TEXT,
    created_at     INTEGER NOT NULL
) STRICT;

-- A member is a key or a person. It stays while either reason for it holds.
CREATE TABLE team_members (
    team_id       INTEGER NOT NULL REFERENCES teams (id) ON DELETE CASCADE,
    kind          TEXT NOT NULL CHECK (kind IN ('key', 'person')),
    member_id     INTEGER NOT NULL,
    by_hand       INTEGER NOT NULL CHECK (by_hand IN (0, 1)),
    from_provider INTEGER NOT NULL CHECK (from_provider IN (0, 1)),
    PRIMARY KEY (team_id, kind, member_id),
    CHECK (by_hand = 1 OR from_provider = 1)
) STRICT;

CREATE INDEX team_members_member ON team_members (kind, member_id);

-- An owner is a key, a person or a team. Deleting the flag deletes its owners.
CREATE TABLE flag_owners (
    flag     TEXT NOT NULL REFERENCES flags (name) ON DELETE CASCADE,
    kind     TEXT NOT NULL CHECK (kind IN ('key', 'person', 'team')),
    owner_id INTEGER NOT NULL,
    PRIMARY KEY (flag, kind, owner_id)
) STRICT;
