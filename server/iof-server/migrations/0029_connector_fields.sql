-- Fields the connector sets: design/fields.md and design/lookup.md.

-- Only a device's field is set by the connector, and a field has one source. A definition's
-- mark never changes, so it says where every value of its field came from.
ALTER TABLE field_definitions ADD COLUMN connector INTEGER NOT NULL DEFAULT 0
    CHECK (connector = 0 OR (connector = 1 AND target = 'device' AND reported = 0));
