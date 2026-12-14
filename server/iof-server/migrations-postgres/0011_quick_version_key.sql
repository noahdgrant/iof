-- `iof_semver_key` as it was, but some forty times as quick: in PL/pgSQL, which keeps its
-- plan from one call to the next. The SQL function was planned again for each value, and a
-- group's condition on a version asks for the key of every device's.
--
-- A text whose order by bytes is semantic version order, build metadata aside, as the
-- server's `iof_semver` collation orders SQLite. What is no version gives NULL, which no
-- comparison holds of. Each of the three numbers has 20 digits, zeros first. A release
-- ends in "~", above the "-" of its pre-releases. Each identifier of a pre-release is "1",
-- its count of digits and a number, or "2", the text and a space, so a shorter list sorts
-- first.
CREATE OR REPLACE FUNCTION iof_semver_key(version text) RETURNS text
    LANGUAGE plpgsql IMMUTABLE STRICT PARALLEL SAFE
    AS $$
DECLARE
    rest text;
    cut int;
    number text;
    identifier text;
    key text;
BEGIN
    IF version !~ ('^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)'
        '(-(0|[1-9][0-9]*|[0-9]*[a-zA-Z-][0-9a-zA-Z-]*)'
        '(\.(0|[1-9][0-9]*|[0-9]*[a-zA-Z-][0-9a-zA-Z-]*))*)?'
        '(\+[0-9a-zA-Z-]+(\.[0-9a-zA-Z-]+)*)?$') THEN
        RETURN NULL;
    END IF;
    rest := split_part(version, '+', 1);
    cut := strpos(rest, '-');
    -- The three numbers.
    version := CASE cut WHEN 0 THEN rest ELSE left(rest, cut - 1) END;
    -- Each fits 64 bits, as any number of under 20 digits does.
    IF length(version) >= 20 THEN
        FOREACH number IN ARRAY string_to_array(version, '.') LOOP
            -- First, as a number can be too long for `numeric`, which is an error.
            IF length(number) > 20 THEN
                RETURN NULL;
            END IF;
            IF number::numeric > 18446744073709551615 THEN
                RETURN NULL;
            END IF;
        END LOOP;
    END IF;
    key := lpad(split_part(version, '.', 1), 20, '0')
        || lpad(split_part(version, '.', 2), 20, '0')
        || lpad(split_part(version, '.', 3), 20, '0');
    IF cut = 0 THEN
        RETURN key || '~';
    END IF;
    key := key || '-';
    FOREACH identifier IN ARRAY string_to_array(substr(rest, cut + 1), '.') LOOP
        key := key || CASE WHEN identifier ~ '^[0-9]+$'
            THEN '1' || lpad(length(identifier)::text, 10, '0') || identifier
            ELSE '2' || identifier || ' ' END;
    END LOOP;
    RETURN key;
END $$;

DROP FUNCTION iof_semver_number(text);

-- `group_members` as it was, but for how it finds what a condition asks of a device. The
-- firmware version is the device's own row's, and a field's value is read by the device and
-- the field's name. The value's key is made once: `OFFSET 0` keeps PostgreSQL from writing
-- it out wherever it is used. The keys a condition compares with are made once for the
-- whole query, in the one subquery that asks nothing of the device or the condition.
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
            SELECT iof_semver_key(v.value) COLLATE "C" AS key, (
                SELECT jsonb_object_agg(o.operands, jsonb_build_array(
                    iof_semver_key(o.operands::json ->> 0),
                    iof_semver_key(o.operands::json ->> 1)))
                FROM group_conditions o
                WHERE o.op IN ('at_least', 'below', 'range')
            ) -> c.operands AS ends
            WHERE c.op IN ('at_least', 'below', 'range')
            OFFSET 0) k ON true
        WHERE c.project = g.project AND c.group_name = g.name);
