-- Fields a device reports: design/fields/v3.md.

-- Only a device's field is reported by devices. A definition's mark never changes, so it
-- says where every value of its field came from.
ALTER TABLE field_definitions ADD COLUMN reported INTEGER NOT NULL DEFAULT 0
    CHECK (reported = 0 OR (reported = 1 AND target = 'device'));

-- When a device's value was set, in Unix milliseconds; NULL for one set before this.
ALTER TABLE device_fields ADD COLUMN set_at INTEGER;
