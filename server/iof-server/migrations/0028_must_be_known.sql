-- Fields that must be known: design/fields.md.

-- Only a device's field can be marked. A definition's mark never changes.
ALTER TABLE field_definitions ADD COLUMN must_be_known INTEGER NOT NULL DEFAULT 0
    CHECK (must_be_known = 0 OR (must_be_known = 1 AND target = 'device'));
