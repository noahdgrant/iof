-- Groups a field makes from its values: design/fields.md, "Groups a field makes".

-- Only a field the connector sets makes groups, and only such a field has a cap. NULL is
-- no cap: IoF sets no default.
ALTER TABLE field_definitions ADD COLUMN makes_groups BIGINT NOT NULL DEFAULT 0
    CHECK (makes_groups = 0 OR (makes_groups = 1 AND connector = 1));
ALTER TABLE field_definitions ADD COLUMN max_groups BIGINT
    CHECK (max_groups IS NULL OR (max_groups > 0 AND makes_groups = 1));

-- The field that made the group, while the field still makes groups. Its one condition is
-- that field equal the value its name gives.
ALTER TABLE groups ADD COLUMN made_by TEXT COLLATE "C";
