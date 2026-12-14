-- A device may have field values before its first check-in, as it may be in a group: an
-- import brings a fleet's values before the fleet (design/import.md). So `device_fields`
-- no longer needs the device, and removing a device removes its values by itself.

DROP VIEW group_members;
DROP VIEW device_values;

CREATE TABLE device_fields_new (
    project   TEXT NOT NULL DEFAULT 'default',
    device_id TEXT NOT NULL,
    target    TEXT NOT NULL DEFAULT 'device' CHECK (target = 'device'),
    name      TEXT NOT NULL,
    value     TEXT NOT NULL,
    set_at    INTEGER,
    PRIMARY KEY (project, device_id, name),
    FOREIGN KEY (project, target, name)
        REFERENCES field_definitions (project, target, name) ON DELETE CASCADE
) STRICT;
INSERT INTO device_fields_new (project, device_id, target, name, value, set_at)
    SELECT project, device_id, target, name, value, set_at FROM device_fields;
DROP TABLE device_fields;
ALTER TABLE device_fields_new RENAME TO device_fields;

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
