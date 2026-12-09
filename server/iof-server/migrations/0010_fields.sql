-- Custom fields on devices and flags, and groups defined by them: design/fields/v1.md.

CREATE TABLE field_definitions (
    project    TEXT NOT NULL REFERENCES projects (name),
    target     TEXT NOT NULL CHECK (target IN ('device', 'flag')),
    name       TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (project, target, name)
) STRICT;

-- `target` is fixed in each table below, so a row can reference only a definition of its
-- own kind.
CREATE TABLE device_fields (
    project   TEXT NOT NULL DEFAULT 'default',
    device_id TEXT NOT NULL,
    target    TEXT NOT NULL DEFAULT 'device' CHECK (target = 'device'),
    name      TEXT NOT NULL,
    value     TEXT NOT NULL,
    PRIMARY KEY (project, device_id, name),
    FOREIGN KEY (project, device_id) REFERENCES devices (project, id) ON DELETE CASCADE,
    FOREIGN KEY (project, target, name)
        REFERENCES field_definitions (project, target, name) ON DELETE CASCADE
) STRICT;

CREATE TABLE flag_fields (
    project TEXT NOT NULL DEFAULT 'default',
    flag    TEXT NOT NULL,
    target  TEXT NOT NULL DEFAULT 'flag' CHECK (target = 'flag'),
    name    TEXT NOT NULL,
    value   TEXT NOT NULL,
    PRIMARY KEY (project, flag, name),
    FOREIGN KEY (project, flag) REFERENCES flags (project, name) ON DELETE CASCADE,
    FOREIGN KEY (project, target, name)
        REFERENCES field_definitions (project, target, name) ON DELETE CASCADE
) STRICT;

-- The terms of a group defined by fields. A definition a term uses can't be deleted: a
-- group with one term fewer would hold more devices than anyone chose.
CREATE TABLE group_matches (
    project    TEXT NOT NULL DEFAULT 'default',
    group_name TEXT NOT NULL,
    target     TEXT NOT NULL DEFAULT 'device' CHECK (target = 'device'),
    name       TEXT NOT NULL,
    value      TEXT NOT NULL,
    PRIMARY KEY (project, group_name, name),
    FOREIGN KEY (project, group_name) REFERENCES groups (project, name) ON DELETE CASCADE,
    FOREIGN KEY (project, target, name) REFERENCES field_definitions (project, target, name)
) STRICT;

-- Who is in each group: the devices it lists, or those that have every term of its match.
-- A group has one or the other, which the API keeps, and a group with neither holds none.
CREATE VIEW group_members (project, group_name, device_id) AS
    SELECT project, group_name, device_id FROM group_devices
    UNION ALL
    SELECT d.project, g.name, d.id
    FROM groups g
    JOIN devices d ON d.project = g.project
    WHERE EXISTS (SELECT 1 FROM group_matches m
                  WHERE m.project = g.project AND m.group_name = g.name)
      AND NOT EXISTS (
          SELECT 1 FROM group_matches m
          WHERE m.project = g.project AND m.group_name = g.name
            AND NOT EXISTS (SELECT 1 FROM device_fields f
                            WHERE f.project = d.project AND f.device_id = d.id
                              AND f.name = m.name AND f.value = m.value));
