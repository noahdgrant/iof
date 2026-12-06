-- Roles and group scope, and who made each change: design/roles/v1.md.
-- An operator key made before this has no role, and is refused until an admin gives it one.

-- NULL for a connector key, which has no role, and for an operator key made before roles.
ALTER TABLE api_keys ADD COLUMN role TEXT CHECK (role IN ('viewer', 'operator', 'admin'));
-- A JSON array of group names, sorted and without repeats, or NULL for every device.
ALTER TABLE api_keys ADD COLUMN groups TEXT
    CHECK (groups IS NULL OR (json_valid(groups) AND json_type(groups) = 'array' AND json_array_length(groups) > 0));

-- A key or, once people sign in, a person. by_id is NULL in entries made before this.
ALTER TABLE change_log ADD COLUMN by_kind TEXT NOT NULL DEFAULT 'key' CHECK (by_kind IN ('key', 'person'));
ALTER TABLE change_log ADD COLUMN by_id INTEGER;
