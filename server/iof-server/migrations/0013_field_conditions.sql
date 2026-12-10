-- A group's conditions: not equal, in a list, not in a list and versions beside equals,
-- all of them or any: design/fields/v2.md.

-- Only a device's field is compared as a version.
ALTER TABLE field_definitions ADD COLUMN version INTEGER NOT NULL DEFAULT 0
    CHECK (version = 0 OR (version = 1 AND target = 'device'));

-- Whether one condition of a group's is enough; otherwise all must hold.
ALTER TABLE groups ADD COLUMN match_any INTEGER NOT NULL DEFAULT 0 CHECK (match_any IN (0, 1));

-- The conditions of a group defined by fields, in the order given. `name` is the field,
-- or NULL for the firmware version. `operands` is a JSON array of text: one value, a
-- list, or a range's two ends. A definition a condition uses can't be deleted: a group
-- with one condition fewer would hold devices nobody chose.
CREATE TABLE group_conditions (
    project    TEXT NOT NULL DEFAULT 'default',
    group_name TEXT NOT NULL,
    position   INTEGER NOT NULL,
    target     TEXT NOT NULL DEFAULT 'device' CHECK (target = 'device'),
    name       TEXT,
    op         TEXT NOT NULL
               CHECK (op IN ('equals', 'not_equals', 'in', 'not_in', 'at_least', 'below', 'range')),
    operands   TEXT NOT NULL CHECK (json_type(operands) = 'array'),
    PRIMARY KEY (project, group_name, position),
    FOREIGN KEY (project, group_name) REFERENCES groups (project, name) ON DELETE CASCADE,
    FOREIGN KEY (project, target, name) REFERENCES field_definitions (project, target, name),
    CHECK (name IS NOT NULL OR op IN ('at_least', 'below', 'range'))
) STRICT;

INSERT INTO group_conditions (project, group_name, position, name, op, operands)
    SELECT project, group_name,
           row_number() OVER (PARTITION BY project, group_name ORDER BY name),
           name, 'equals', json_array(value)
    FROM group_matches;

DROP VIEW group_members;
DROP TABLE group_matches;

-- What a condition can be asked of: each field a device has a value for, and its firmware
-- version, with no name. A device has no row for what it has no value for, so it meets no
-- condition on it, not_equals and not_in included.
CREATE VIEW device_values (project, device_id, name, value) AS
    SELECT project, device_id, name, value FROM device_fields
    UNION ALL
    SELECT project, id, NULL, firmware_version FROM devices WHERE firmware_version IS NOT NULL;

-- Who is in each group: the devices it lists, or those that meet its conditions. A group
-- has one or the other, which the API keeps, and a group with neither holds none. The
-- collation `iof_semver` is the server's: semantic version order, with what is no version
-- below every version, so a value from '0.0.0-0' up is a version.
CREATE VIEW group_members (project, group_name, device_id) AS
    SELECT project, group_name, device_id FROM group_devices
    UNION ALL
    SELECT d.project, g.name, d.id
    FROM groups g
    JOIN devices d ON d.project = g.project
    WHERE (
        SELECT sum(EXISTS (
                   SELECT 1 FROM device_values v
                   WHERE v.project = d.project AND v.device_id = d.id AND v.name IS c.name
                     AND CASE c.op
                         WHEN 'equals' THEN v.value IN (SELECT value FROM json_each(c.operands))
                         WHEN 'in' THEN v.value IN (SELECT value FROM json_each(c.operands))
                         WHEN 'not_equals'
                             THEN v.value NOT IN (SELECT value FROM json_each(c.operands))
                         WHEN 'not_in'
                             THEN v.value NOT IN (SELECT value FROM json_each(c.operands))
                         WHEN 'at_least'
                             THEN v.value COLLATE iof_semver >= json_extract(c.operands, '$[0]')
                         WHEN 'below'
                             THEN v.value COLLATE iof_semver >= '0.0.0-0'
                              AND v.value COLLATE iof_semver < json_extract(c.operands, '$[0]')
                         WHEN 'range'
                             THEN v.value COLLATE iof_semver >= json_extract(c.operands, '$[0]')
                              AND v.value COLLATE iof_semver <= json_extract(c.operands, '$[1]')
                         END
               )) >= CASE g.match_any WHEN 1 THEN 1 ELSE count(*) END
        FROM group_conditions c
        WHERE c.project = g.project AND c.group_name = g.name);
