-- A device field can be given another source (IOF-407): design/fields.md, "Edit a field". Who
-- gave a value before that, while the field's source of now has not given one: `operator`,
-- `device`, `connector` or `plugin`, or NULL for one the field's source gave.
ALTER TABLE device_fields ADD COLUMN given_by TEXT COLLATE "C"
    CHECK (given_by IS NULL OR given_by IN ('operator', 'device', 'connector', 'plugin'));
