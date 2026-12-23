-- What a copy of the server remembers of a project for its check-ins is good while
-- `projects.settings_version` is the one it read it under: design/server.md, "What a copy
-- remembers". These triggers give the project a new one in the transaction of every write
-- that changes it, so no write can forget to, whoever makes it. A version is random, so it
-- names one state of the project for good: neither a rolled-back change, a rename, a restore
-- nor a database that failed over brings one back for other settings.
--
-- What check-ins write themselves gives none, or they would wait for each other: a flag's
-- `declared`, a key's `last_used_at`, and a group a field makes, which nothing uses yet.
-- What belongs to one device gives none either, as a check-in reads it each time: a
-- device's own setting, its fields, the groups that list it and the freezes that keep it.
-- `project_settings.rs` lists the tables and columns, and its tests hold these to it.

ALTER TABLE projects ADD COLUMN settings_version TEXT NOT NULL DEFAULT '';
UPDATE projects SET settings_version = lower(hex(randomblob(16)));

CREATE TRIGGER settings_version_projects_insert AFTER INSERT ON projects BEGIN
    UPDATE projects SET settings_version = lower(hex(randomblob(16))) WHERE name = NEW.name;
END;
CREATE TRIGGER settings_version_projects_update AFTER UPDATE OF name, is_default ON projects BEGIN
    UPDATE projects SET settings_version = lower(hex(randomblob(16))) WHERE name = NEW.name;
END;

CREATE TRIGGER settings_version_flags_insert AFTER INSERT ON flags
BEGIN
    UPDATE projects SET settings_version = lower(hex(randomblob(16)))
    WHERE name = NEW.project;
END;

CREATE TRIGGER settings_version_flags_update AFTER UPDATE OF project, name, state ON flags
BEGIN
    UPDATE projects SET settings_version = lower(hex(randomblob(16)))
    WHERE name IN (OLD.project, NEW.project);
END;

CREATE TRIGGER settings_version_flags_delete AFTER DELETE ON flags
BEGIN
    UPDATE projects SET settings_version = lower(hex(randomblob(16)))
    WHERE name = OLD.project;
END;

CREATE TRIGGER settings_version_flag_limits_insert AFTER INSERT ON flag_limits
BEGIN
    UPDATE projects SET settings_version = lower(hex(randomblob(16)))
    WHERE name = NEW.project;
END;

CREATE TRIGGER settings_version_flag_limits_update AFTER UPDATE ON flag_limits
BEGIN
    UPDATE projects SET settings_version = lower(hex(randomblob(16)))
    WHERE name IN (OLD.project, NEW.project);
END;

CREATE TRIGGER settings_version_flag_limits_delete AFTER DELETE ON flag_limits
BEGIN
    UPDATE projects SET settings_version = lower(hex(randomblob(16)))
    WHERE name = OLD.project;
END;

CREATE TRIGGER settings_version_settings_insert AFTER INSERT ON settings
WHEN NEW.scope <> 'device'
BEGIN
    UPDATE projects SET settings_version = lower(hex(randomblob(16)))
    WHERE name = NEW.project;
END;

CREATE TRIGGER settings_version_settings_update AFTER UPDATE ON settings
WHEN OLD.scope <> 'device' OR NEW.scope <> 'device'
BEGIN
    UPDATE projects SET settings_version = lower(hex(randomblob(16)))
    WHERE name IN (OLD.project, NEW.project);
END;

CREATE TRIGGER settings_version_settings_delete AFTER DELETE ON settings
WHEN OLD.scope <> 'device'
BEGIN
    UPDATE projects SET settings_version = lower(hex(randomblob(16)))
    WHERE name = OLD.project;
END;

CREATE TRIGGER settings_version_disabled_flags_insert AFTER INSERT ON disabled_flags
BEGIN
    UPDATE projects SET settings_version = lower(hex(randomblob(16)))
    WHERE name = NEW.project;
END;

CREATE TRIGGER settings_version_disabled_flags_update AFTER UPDATE ON disabled_flags
BEGIN
    UPDATE projects SET settings_version = lower(hex(randomblob(16)))
    WHERE name IN (OLD.project, NEW.project);
END;

CREATE TRIGGER settings_version_disabled_flags_delete AFTER DELETE ON disabled_flags
BEGIN
    UPDATE projects SET settings_version = lower(hex(randomblob(16)))
    WHERE name = OLD.project;
END;

CREATE TRIGGER settings_version_frozen_flags_insert AFTER INSERT ON frozen_flags
BEGIN
    UPDATE projects SET settings_version = lower(hex(randomblob(16)))
    WHERE name = NEW.project;
END;

CREATE TRIGGER settings_version_frozen_flags_update AFTER UPDATE ON frozen_flags
BEGIN
    UPDATE projects SET settings_version = lower(hex(randomblob(16)))
    WHERE name IN (OLD.project, NEW.project);
END;

CREATE TRIGGER settings_version_frozen_flags_delete AFTER DELETE ON frozen_flags
BEGIN
    UPDATE projects SET settings_version = lower(hex(randomblob(16)))
    WHERE name = OLD.project;
END;

CREATE TRIGGER settings_version_groups_update AFTER UPDATE ON groups
BEGIN
    UPDATE projects SET settings_version = lower(hex(randomblob(16)))
    WHERE name IN (OLD.project, NEW.project);
END;

CREATE TRIGGER settings_version_groups_delete AFTER DELETE ON groups
BEGIN
    UPDATE projects SET settings_version = lower(hex(randomblob(16)))
    WHERE name = OLD.project;
END;

CREATE TRIGGER settings_version_group_conditions_insert AFTER INSERT ON group_conditions
WHEN EXISTS (SELECT 1 FROM settings WHERE project = NEW.project AND scope = 'group'
        AND scope_id = NEW.group_name)
    OR EXISTS (SELECT 1 FROM standing_exclusions WHERE project = NEW.project
        AND group_name = NEW.group_name)
BEGIN
    UPDATE projects SET settings_version = lower(hex(randomblob(16)))
    WHERE name = NEW.project;
END;

CREATE TRIGGER settings_version_group_conditions_update AFTER UPDATE ON group_conditions
BEGIN
    UPDATE projects SET settings_version = lower(hex(randomblob(16)))
    WHERE name IN (OLD.project, NEW.project);
END;

CREATE TRIGGER settings_version_group_conditions_delete AFTER DELETE ON group_conditions
WHEN EXISTS (SELECT 1 FROM settings WHERE project = OLD.project AND scope = 'group'
        AND scope_id = OLD.group_name)
    OR EXISTS (SELECT 1 FROM standing_exclusions WHERE project = OLD.project
        AND group_name = OLD.group_name)
BEGIN
    UPDATE projects SET settings_version = lower(hex(randomblob(16)))
    WHERE name = OLD.project;
END;

CREATE TRIGGER settings_version_standing_exclusions_insert AFTER INSERT ON standing_exclusions
BEGIN
    UPDATE projects SET settings_version = lower(hex(randomblob(16)))
    WHERE name = NEW.project;
END;

CREATE TRIGGER settings_version_standing_exclusions_update AFTER UPDATE ON standing_exclusions
BEGIN
    UPDATE projects SET settings_version = lower(hex(randomblob(16)))
    WHERE name IN (OLD.project, NEW.project);
END;

CREATE TRIGGER settings_version_standing_exclusions_delete AFTER DELETE ON standing_exclusions
BEGIN
    UPDATE projects SET settings_version = lower(hex(randomblob(16)))
    WHERE name = OLD.project;
END;

CREATE TRIGGER settings_version_field_definitions_insert AFTER INSERT ON field_definitions
BEGIN
    UPDATE projects SET settings_version = lower(hex(randomblob(16)))
    WHERE name = NEW.project;
END;

CREATE TRIGGER settings_version_field_definitions_update AFTER UPDATE ON field_definitions
BEGIN
    UPDATE projects SET settings_version = lower(hex(randomblob(16)))
    WHERE name IN (OLD.project, NEW.project);
END;

CREATE TRIGGER settings_version_field_definitions_delete AFTER DELETE ON field_definitions
BEGIN
    UPDATE projects SET settings_version = lower(hex(randomblob(16)))
    WHERE name = OLD.project;
END;

CREATE TRIGGER settings_version_api_keys_insert AFTER INSERT ON api_keys
BEGIN
    UPDATE projects SET settings_version = lower(hex(randomblob(16)))
    WHERE name = NEW.project;
END;

CREATE TRIGGER settings_version_api_keys_update AFTER UPDATE OF id, project, name, kind, fingerprint, revoked_at ON api_keys
BEGIN
    UPDATE projects SET settings_version = lower(hex(randomblob(16)))
    WHERE name IN (OLD.project, NEW.project);
END;

CREATE TRIGGER settings_version_api_keys_delete AFTER DELETE ON api_keys
BEGIN
    UPDATE projects SET settings_version = lower(hex(randomblob(16)))
    WHERE name = OLD.project;
END;

-- A check-in reads its device's own settings alone.
CREATE INDEX settings_device ON settings (project, scope_id) WHERE scope = 'device';
