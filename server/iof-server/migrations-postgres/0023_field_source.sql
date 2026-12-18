-- Fields a plugin sets, and when the field source last answered for each device:
-- design/lookup.md, "From a plugin" (IOF-337, IOF-338, IOF-339).

-- Only a device's field is set by a plugin, and a field has one source. A definition's
-- mark never changes, so it says where every value of its field came from.
ALTER TABLE field_definitions ADD COLUMN plugin BIGINT NOT NULL DEFAULT 0
    CHECK (plugin = 0 OR (plugin = 1 AND target = 'device' AND reported = 0 AND connector = 0));

-- When the field source last answered values for the device, which it is told, and when the
-- call began whose answer was last kept, so an answer from an earlier call is dropped.
ALTER TABLE devices ADD COLUMN supplied_at BIGINT;
ALTER TABLE devices ADD COLUMN supply_started_at BIGINT;

-- A field a plugin sets makes groups too. PostgreSQL named 0017's check of `makes_groups`,
-- which names two columns, by the table and its place among such checks.
ALTER TABLE field_definitions DROP CONSTRAINT field_definitions_check4;
ALTER TABLE field_definitions ADD CONSTRAINT field_definitions_makes_groups_check
    CHECK (makes_groups = 0 OR (makes_groups = 1 AND (connector = 1 OR plugin = 1)));
