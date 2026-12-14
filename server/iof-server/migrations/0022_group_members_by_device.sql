-- `group_members` as it was, but for how it finds what a condition asks of a device: by the
-- device and the field's name. Through the view `device_values` SQLite first read the values
-- of every device of the project, however few devices were asked about. PostgreSQL does not.
DROP VIEW group_members;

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
