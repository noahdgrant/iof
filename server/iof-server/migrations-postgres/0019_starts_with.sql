-- A condition can be that a value starts with one of a list of prefixes: `starts_with`
-- (IOF-385, design/fields.md, "Groups defined by fields"). The table's check of `op` takes
-- it, and `group_members` as 0018 left it tests it.

ALTER TABLE group_conditions DROP CONSTRAINT group_conditions_op_check;
ALTER TABLE group_conditions ADD CONSTRAINT group_conditions_op_check
    CHECK (op IN ('equals', 'not_equals', 'in', 'not_in', 'starts_with', 'at_least', 'below',
                  'range'));

-- A prefix is compared as text, byte by byte, case included, and not with LIKE, in which `_`
-- and `%` are wildcards.
CREATE OR REPLACE VIEW group_members (project, group_name, device_id) AS
    SELECT project, group_name, device_id FROM group_devices
    UNION ALL
    SELECT d.project, g.name, d.id
    FROM groups g
    JOIN devices d ON d.project = g.project
    WHERE (
        SELECT sum(CASE WHEN CASE c.op
                         WHEN 'equals' THEN v.value IN (SELECT value FROM json_each(c.operands))
                         WHEN 'in' THEN v.value IN (SELECT value FROM json_each(c.operands))
                         WHEN 'not_equals'
                             THEN v.value NOT IN (SELECT value FROM json_each(c.operands))
                         WHEN 'not_in'
                             THEN v.value NOT IN (SELECT value FROM json_each(c.operands))
                         WHEN 'starts_with' THEN EXISTS (
                             SELECT 1 FROM json_each(c.operands) p
                             WHERE left(v.value, length(p.value)) COLLATE "C"
                                 = p.value COLLATE "C")
                         WHEN 'at_least' THEN k.key >= (k.ends ->> 0)
                         WHEN 'below' THEN k.key < (k.ends ->> 0)
                         WHEN 'range' THEN k.key BETWEEN (k.ends ->> 0) AND (k.ends ->> 1)
                         END
               THEN 1 ELSE 0 END) >= CASE g.match_any WHEN 1 THEN 1 ELSE count(*) END
        FROM group_conditions c
        CROSS JOIN LATERAL (
            SELECT CASE WHEN c.name IS NULL THEN d.firmware_version ELSE (
                SELECT f.value FROM device_fields f
                WHERE f.project = d.project AND f.device_id = d.id AND f.name = c.name
            ) END AS value OFFSET 0) v
        LEFT JOIN LATERAL (
            SELECT iof_version_key(v.value) COLLATE "C" AS key, (
                SELECT jsonb_object_agg(o.operands, jsonb_build_array(
                    iof_version_key(o.operands::json ->> 0),
                    iof_version_key(o.operands::json ->> 1)))
                FROM group_conditions o
                WHERE o.op IN ('at_least', 'below', 'range')
            ) -> c.operands AS ends
            WHERE c.op IN ('at_least', 'below', 'range')
            OFFSET 0) k ON true
        WHERE c.project = g.project AND c.group_name = g.name);
