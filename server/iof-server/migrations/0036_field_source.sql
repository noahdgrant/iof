-- Fields a plugin sets, and when the field source last answered for each device:
-- design/lookup.md, "From a plugin" (IOF-337, IOF-338, IOF-339).

-- Only a device's field is set by a plugin, and a field has one source. A definition's
-- mark never changes, so it says where every value of its field came from.
ALTER TABLE field_definitions ADD COLUMN plugin INTEGER NOT NULL DEFAULT 0
    CHECK (plugin = 0 OR (plugin = 1 AND target = 'device' AND reported = 0 AND connector = 0));

-- When the field source last answered values for the device, which it is told, and when the
-- call began whose answer was last kept, so an answer from an earlier call is dropped.
ALTER TABLE devices ADD COLUMN supplied_at INTEGER;
ALTER TABLE devices ADD COLUMN supply_started_at INTEGER;

-- A field a plugin sets makes groups too. SQLite can't change a column's check, so the two
-- columns are taken off, their own checks with them, and put back with the new one.
CREATE TEMP TABLE field_marks AS
    SELECT project, target, name, makes_groups, max_groups FROM field_definitions
    WHERE makes_groups = 1;
ALTER TABLE field_definitions DROP COLUMN max_groups;
ALTER TABLE field_definitions DROP COLUMN makes_groups;
ALTER TABLE field_definitions ADD COLUMN makes_groups INTEGER NOT NULL DEFAULT 0
    CHECK (makes_groups = 0 OR (makes_groups = 1 AND (connector = 1 OR plugin = 1)));
ALTER TABLE field_definitions ADD COLUMN max_groups INTEGER
    CHECK (max_groups IS NULL OR (max_groups > 0 AND makes_groups = 1));
UPDATE field_definitions SET
    makes_groups = 1,
    max_groups = (SELECT m.max_groups FROM field_marks m
                  WHERE m.project = field_definitions.project
                    AND m.target = field_definitions.target AND m.name = field_definitions.name)
    WHERE EXISTS (SELECT 1 FROM field_marks m
                  WHERE m.project = field_definitions.project
                    AND m.target = field_definitions.target AND m.name = field_definitions.name);
DROP TABLE field_marks;
