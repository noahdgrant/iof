-- A condition can be that a value starts with one of a list of prefixes: `starts_with`
-- (IOF-385, design/fields.md, "Groups defined by fields"). The table's check of `op` takes
-- it, which in SQLite means building the table again, and `group_members` as 0032 left it
-- tests it.

DROP VIEW group_members;

CREATE TABLE group_conditions_new (
    project    TEXT NOT NULL DEFAULT 'default',
    group_name TEXT NOT NULL,
    position   INTEGER NOT NULL,
    target     TEXT NOT NULL DEFAULT 'device' CHECK (target = 'device'),
    name       TEXT,
    op         TEXT NOT NULL CHECK (op IN ('equals', 'not_equals', 'in', 'not_in',
                                           'starts_with', 'at_least', 'below', 'range')),
    operands   TEXT NOT NULL CHECK (json_type(operands) = 'array'),
    PRIMARY KEY (project, group_name, position),
    FOREIGN KEY (project, group_name) REFERENCES groups (project, name) ON DELETE CASCADE,
    FOREIGN KEY (project, target, name) REFERENCES field_definitions (project, target, name),
    CHECK (name IS NOT NULL OR op IN ('at_least', 'below', 'range'))
) STRICT;
INSERT INTO group_conditions_new (project, group_name, position, target, name, op, operands)
    SELECT project, group_name, position, target, name, op, operands FROM group_conditions;
DROP TABLE group_conditions;
ALTER TABLE group_conditions_new RENAME TO group_conditions;

-- Who is in each group: the devices it lists, or those that meet its conditions. A group
-- has one or the other, which the API keeps, and a group with neither holds none. What is
-- no version sorts below every version, so a value from '0-0', the lowest, up is one. A
-- prefix is compared as text, case included, and not with LIKE, in which `_` and `%` are
-- wildcards and the case of ASCII letters is ignored.
CREATE VIEW group_members (project, group_name, device_id) AS
    SELECT project, group_name, device_id FROM group_devices
    UNION ALL
    SELECT d.project, g.name, d.id
    FROM groups g
    JOIN devices d ON d.project = g.project
    WHERE (
        SELECT sum(EXISTS (
                   SELECT 1 FROM (
                       SELECT CASE WHEN c.name IS NULL THEN d.firmware_version ELSE (
                           SELECT f.value FROM device_fields f
                           WHERE f.project = d.project AND f.device_id = d.id AND f.name = c.name
                       ) END AS value) v
                   WHERE v.value IS NOT NULL
                     AND CASE c.op
                         WHEN 'equals' THEN v.value IN (SELECT value FROM json_each(c.operands))
                         WHEN 'in' THEN v.value IN (SELECT value FROM json_each(c.operands))
                         WHEN 'not_equals'
                             THEN v.value NOT IN (SELECT value FROM json_each(c.operands))
                         WHEN 'not_in'
                             THEN v.value NOT IN (SELECT value FROM json_each(c.operands))
                         WHEN 'starts_with' THEN EXISTS (
                             SELECT 1 FROM json_each(c.operands) p
                             WHERE substr(v.value, 1, length(p.value)) = p.value)
                         WHEN 'at_least'
                             THEN v.value COLLATE iof_version >= json_extract(c.operands, '$[0]')
                         WHEN 'below'
                             THEN v.value COLLATE iof_version >= '0-0'
                              AND v.value COLLATE iof_version < json_extract(c.operands, '$[0]')
                         WHEN 'range'
                             THEN v.value COLLATE iof_version >= json_extract(c.operands, '$[0]')
                              AND v.value COLLATE iof_version <= json_extract(c.operands, '$[1]')
                         END
               )) >= CASE g.match_any WHEN 1 THEN 1 ELSE count(*) END
        FROM group_conditions c
        WHERE c.project = g.project AND c.group_name = g.name);
