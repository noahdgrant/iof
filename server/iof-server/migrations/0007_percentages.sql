-- A percentage is a setting beside on and off, for all devices or a group, stored as its
-- text such as '25%' with no sign or leading zero: design/percentage/v1.md.
--
-- SQLite cannot change a CHECK, so the table is made again beside the old one.

CREATE TABLE new_settings (
    flag     TEXT NOT NULL,
    scope    TEXT NOT NULL CHECK (scope IN ('all', 'group', 'device')),
    scope_id TEXT NOT NULL,
    value    TEXT NOT NULL CHECK (value IN ('on', 'off') OR (scope <> 'device'
        AND value = CAST(CAST(value AS INTEGER) AS TEXT) || '%'
        AND CAST(value AS INTEGER) BETWEEN 0 AND 100)),
    project  TEXT NOT NULL DEFAULT 'default',
    PRIMARY KEY (project, flag, scope, scope_id),
    FOREIGN KEY (project, flag) REFERENCES flags (project, name) ON DELETE CASCADE,
    CHECK ((scope = 'all') = (scope_id = ''))
) STRICT;

INSERT INTO new_settings (flag, scope, scope_id, value, project)
    SELECT flag, scope, scope_id, value, project FROM settings;
DROP TABLE settings;
ALTER TABLE new_settings RENAME TO settings;
