-- A flag is active, or closed as kept or as dropped: design/lifecycle.md.
--
-- `made_default` and `deprecated` become `active`, which changes nothing on any device, and
-- `retired` becomes `dropped`, which is off as it was. The change log keeps the names of
-- the states a flag had when an entry was written.
--
-- SQLite cannot change a CHECK, so the column is made again beside the old one.
ALTER TABLE flags ADD COLUMN new_state TEXT NOT NULL DEFAULT 'active'
    CHECK (new_state IN ('active', 'kept', 'dropped'));
UPDATE flags SET new_state = 'dropped' WHERE state = 'retired';
ALTER TABLE flags DROP COLUMN state;
ALTER TABLE flags RENAME COLUMN new_state TO state;

-- Whether a device has ever declared the flag, since its name is then never used again.
-- Nothing says which of the flags already here were once declared, so each counts as one
-- that was.
ALTER TABLE flags ADD COLUMN declared INTEGER NOT NULL DEFAULT 0 CHECK (declared IN (0, 1));
UPDATE flags SET declared = 1;

-- The deleted flags that a device had declared, whose names and identifiers stay taken.
CREATE TABLE deleted_flags (
    project    TEXT NOT NULL REFERENCES projects (name),
    name       TEXT NOT NULL,
    deleted_at INTEGER NOT NULL,
    PRIMARY KEY (project, name)
) STRICT;

-- Closing a flag has a permission of its own. Whoever could retire a flag can close one.
UPDATE roles SET permissions =
    replace(permissions, '"flags.delete"', '"flags.close","flags.delete"');
