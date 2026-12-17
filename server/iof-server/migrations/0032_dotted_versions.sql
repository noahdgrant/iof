-- `group_members` as it was, but for the collation it compares versions with: `iof_version`,
-- which also orders versions of any number of dotted numbers (design/fields.md, "Groups
-- defined by fields"). It is the server's, and replaces `iof_semver`.
DROP VIEW group_members;

-- Who is in each group: the devices it lists, or those that meet its conditions. A group
-- has one or the other, which the API keeps, and a group with neither holds none. What is
-- no version sorts below every version, so a value from '0-0', the lowest, up is one.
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
