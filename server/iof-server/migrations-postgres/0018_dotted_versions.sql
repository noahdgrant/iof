-- `iof_version_key` in place of `iof_semver_key`: it also keys versions of any number of
-- dotted numbers, as the server's `iof_version` collation orders SQLite (design/fields.md,
-- "Groups defined by fields"). It is as quick as that was: in PL/pgSQL, which keeps its plan
-- from one call to the next (design/server/decisions/2026-12-14-versions-on-postgresql.md),
-- and with as few statements, since each costs more than the work in it.
--
-- A text whose order by bytes is the order of versions, build metadata aside. What is no
-- version gives NULL, which no comparison holds of. Each number is written without the zeros
-- it starts with, after its count of digits: one digit, or ":" and ten for ten digits or
-- more. A number that is 0 is ".", and those at the end are left out, so that a version with
-- more numbers is the later and `2.3` is `2.3.0`. A release ends in ",", above the "+" of its
-- pre-releases and below the "." of a 0 and the digits of another number. Each identifier of
-- a pre-release is "1", its count of digits and a number, or "2", the text and a space, so a
-- shorter list sorts first.
CREATE FUNCTION iof_version_key(version text) RETURNS text
    LANGUAGE plpgsql IMMUTABLE STRICT PARALLEL SAFE
    AS $$
DECLARE
    rest text;
    numbers text;
    pre_release text;
    key text;
BEGIN
    IF version !~ ('^[0-9]+(\.[0-9]+)*'
        '(-(0|[1-9][0-9]*|[0-9]*[a-zA-Z-][0-9a-zA-Z-]*)'
        '(\.(0|[1-9][0-9]*|[0-9]*[a-zA-Z-][0-9a-zA-Z-]*))*)?'
        '(\+[0-9a-zA-Z-]+(\.[0-9a-zA-Z-]+)*)?$') THEN
        RETURN NULL;
    END IF;
    rest := split_part(version, '+', 1);
    numbers := split_part(rest, '-', 1);
    -- The first five numbers, one past the last being '' and so 0, and the first three
    -- identifiers of a pre-release, are written out in an expression, and each is made again
    -- wherever it is used: a statement costs more than the work in it, and a query more
    -- still. A version with more, which is rare, has the rest made by a query, in one
    -- statement: a text added to in a loop is copied whole each time, which a long version
    -- makes slow.
    key := CASE length(ltrim(split_part(numbers, '.', 1), '0'))
            WHEN 0 THEN '.' WHEN 1 THEN '1' WHEN 2 THEN '2' WHEN 3 THEN '3'
            ELSE CASE WHEN length(ltrim(split_part(numbers, '.', 1), '0')) < 10
                THEN chr(48 + length(ltrim(split_part(numbers, '.', 1), '0')))
                ELSE ':' || lpad(length(ltrim(split_part(numbers, '.', 1), '0'))::text, 10, '0') END
            END || ltrim(split_part(numbers, '.', 1), '0')
        || CASE length(ltrim(split_part(numbers, '.', 2), '0'))
            WHEN 0 THEN '.' WHEN 1 THEN '1' WHEN 2 THEN '2' WHEN 3 THEN '3'
            ELSE CASE WHEN length(ltrim(split_part(numbers, '.', 2), '0')) < 10
                THEN chr(48 + length(ltrim(split_part(numbers, '.', 2), '0')))
                ELSE ':' || lpad(length(ltrim(split_part(numbers, '.', 2), '0'))::text, 10, '0') END
            END || ltrim(split_part(numbers, '.', 2), '0')
        || CASE length(ltrim(split_part(numbers, '.', 3), '0'))
            WHEN 0 THEN '.' WHEN 1 THEN '1' WHEN 2 THEN '2' WHEN 3 THEN '3'
            ELSE CASE WHEN length(ltrim(split_part(numbers, '.', 3), '0')) < 10
                THEN chr(48 + length(ltrim(split_part(numbers, '.', 3), '0')))
                ELSE ':' || lpad(length(ltrim(split_part(numbers, '.', 3), '0'))::text, 10, '0') END
            END || ltrim(split_part(numbers, '.', 3), '0');
    IF split_part(numbers, '.', 4) <> '' THEN
        key := key || CASE length(ltrim(split_part(numbers, '.', 4), '0'))
                WHEN 0 THEN '.' WHEN 1 THEN '1' WHEN 2 THEN '2' WHEN 3 THEN '3'
                ELSE CASE WHEN length(ltrim(split_part(numbers, '.', 4), '0')) < 10
                    THEN chr(48 + length(ltrim(split_part(numbers, '.', 4), '0')))
                    ELSE ':' || lpad(length(ltrim(split_part(numbers, '.', 4), '0'))::text,
                        10, '0') END
                END || ltrim(split_part(numbers, '.', 4), '0')
            || CASE length(ltrim(split_part(numbers, '.', 5), '0'))
                WHEN 0 THEN '.' WHEN 1 THEN '1' WHEN 2 THEN '2' WHEN 3 THEN '3'
                ELSE CASE WHEN length(ltrim(split_part(numbers, '.', 5), '0')) < 10
                    THEN chr(48 + length(ltrim(split_part(numbers, '.', 5), '0')))
                    ELSE ':' || lpad(length(ltrim(split_part(numbers, '.', 5), '0'))::text,
                        10, '0') END
                END || ltrim(split_part(numbers, '.', 5), '0');
        IF split_part(numbers, '.', 6) <> '' THEN
            key := key || array_to_string(ARRAY(
                SELECT CASE length(n)
                        WHEN 0 THEN '.' WHEN 1 THEN '1' WHEN 2 THEN '2' WHEN 3 THEN '3'
                        ELSE CASE WHEN length(n) < 10
                            THEN chr(48 + length(n))
                            ELSE ':' || lpad(length(n)::text, 10, '0') END
                        END || n
                FROM unnest((string_to_array(numbers, '.'))[6:])
                        WITH ORDINALITY AS t(number, place),
                    LATERAL ltrim(number, '0') AS n
                ORDER BY place), '');
        END IF;
    END IF;
    IF length(numbers) = length(rest) THEN
        RETURN rtrim(key, '.') || ',';
    END IF;
    key := rtrim(key, '.') || '+';
    pre_release := substr(rest, length(numbers) + 2);
    key := key || CASE WHEN split_part(pre_release, '.', 1) ~ '^[0-9]+$'
            THEN '1' || lpad(length(split_part(pre_release, '.', 1))::text, 10, '0')
                || split_part(pre_release, '.', 1)
            ELSE '2' || split_part(pre_release, '.', 1) || ' ' END
        || CASE split_part(pre_release, '.', 2) WHEN '' THEN ''
            ELSE CASE WHEN split_part(pre_release, '.', 2) ~ '^[0-9]+$'
                THEN '1' || lpad(length(split_part(pre_release, '.', 2))::text, 10, '0')
                    || split_part(pre_release, '.', 2)
                ELSE '2' || split_part(pre_release, '.', 2) || ' ' END END;
    IF split_part(pre_release, '.', 3) = '' THEN
        RETURN key;
    END IF;
    key := key || CASE WHEN split_part(pre_release, '.', 3) ~ '^[0-9]+$'
            THEN '1' || lpad(length(split_part(pre_release, '.', 3))::text, 10, '0')
                || split_part(pre_release, '.', 3)
            ELSE '2' || split_part(pre_release, '.', 3) || ' ' END;
    IF split_part(pre_release, '.', 4) = '' THEN
        RETURN key;
    END IF;
    RETURN key || array_to_string(ARRAY(
        SELECT CASE WHEN identifier ~ '^[0-9]+$'
            THEN '1' || lpad(length(identifier)::text, 10, '0')
                || identifier
            ELSE '2' || identifier || ' ' END
        FROM unnest((string_to_array(pre_release, '.'))[4:])
            WITH ORDINALITY AS t(identifier, place)
        ORDER BY place), '');
END $$;

-- `group_members` as it was, with the new function.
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

DROP FUNCTION iof_semver_key(text);
