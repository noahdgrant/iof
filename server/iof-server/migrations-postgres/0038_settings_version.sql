-- As migrations/0048_settings_version.sql, which says why.

ALTER TABLE projects ADD COLUMN settings_version TEXT COLLATE "C" NOT NULL
    DEFAULT gen_random_uuid()::text;

CREATE FUNCTION iof_project_renamed() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
    NEW.settings_version := gen_random_uuid()::text;
    RETURN NEW;
END $$;
CREATE TRIGGER settings_version_projects_update BEFORE UPDATE OF name, is_default ON projects
    FOR EACH ROW EXECUTE FUNCTION iof_project_renamed();

-- Once for each project in a transaction, however many rows it writes, as each update of
-- one row in a transaction passes over all those before it. The setting that says so ends
-- with the transaction, and a savepoint rolled back takes it back with the version.
CREATE FUNCTION iof_new_settings_version(of_project text) RETURNS void LANGUAGE plpgsql AS $$
DECLARE
    given text := coalesce(current_setting('iof.settings_versions', true), '');
BEGIN
    IF position(' ' || of_project || ' ' IN given) > 0 THEN
        RETURN;
    END IF;
    UPDATE projects SET settings_version = gen_random_uuid()::text WHERE name = of_project;
    PERFORM set_config('iof.settings_versions', given || ' ' || of_project || ' ', true);
END $$;

CREATE FUNCTION iof_settings_changed() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN
    IF TG_OP <> 'INSERT' THEN
        PERFORM iof_new_settings_version(OLD.project);
    END IF;
    IF TG_OP <> 'DELETE' THEN
        PERFORM iof_new_settings_version(NEW.project);
    END IF;
    RETURN NULL;
END $$;

-- A condition of a group that nothing uses changes no device's set.
CREATE FUNCTION iof_condition_changed() RETURNS trigger LANGUAGE plpgsql AS $$
DECLARE
    changed group_conditions%ROWTYPE;
BEGIN
    IF TG_OP = 'DELETE' THEN
        changed := OLD;
    ELSE
        changed := NEW;
    END IF;
    IF TG_OP = 'UPDATE' OR EXISTS (
            SELECT 1 FROM settings WHERE project = changed.project AND scope = 'group'
                AND scope_id = changed.group_name)
        OR EXISTS (
            SELECT 1 FROM standing_exclusions WHERE project = changed.project
                AND group_name = changed.group_name) THEN
        PERFORM iof_new_settings_version(changed.project);
    END IF;
    RETURN NULL;
END $$;

CREATE TRIGGER settings_version_flags_insert AFTER INSERT ON flags
    FOR EACH ROW EXECUTE FUNCTION iof_settings_changed();

CREATE TRIGGER settings_version_flags_update AFTER UPDATE OF project, name, state ON flags
    FOR EACH ROW EXECUTE FUNCTION iof_settings_changed();

CREATE TRIGGER settings_version_flags_delete AFTER DELETE ON flags
    FOR EACH ROW EXECUTE FUNCTION iof_settings_changed();

CREATE TRIGGER settings_version_flag_limits_insert AFTER INSERT ON flag_limits
    FOR EACH ROW EXECUTE FUNCTION iof_settings_changed();

CREATE TRIGGER settings_version_flag_limits_update AFTER UPDATE ON flag_limits
    FOR EACH ROW EXECUTE FUNCTION iof_settings_changed();

CREATE TRIGGER settings_version_flag_limits_delete AFTER DELETE ON flag_limits
    FOR EACH ROW EXECUTE FUNCTION iof_settings_changed();

CREATE TRIGGER settings_version_settings_insert AFTER INSERT ON settings
    FOR EACH ROW WHEN (NEW.scope <> 'device') EXECUTE FUNCTION iof_settings_changed();

CREATE TRIGGER settings_version_settings_update AFTER UPDATE ON settings
    FOR EACH ROW WHEN (OLD.scope <> 'device' OR NEW.scope <> 'device') EXECUTE FUNCTION iof_settings_changed();

CREATE TRIGGER settings_version_settings_delete AFTER DELETE ON settings
    FOR EACH ROW WHEN (OLD.scope <> 'device') EXECUTE FUNCTION iof_settings_changed();

CREATE TRIGGER settings_version_disabled_flags_insert AFTER INSERT ON disabled_flags
    FOR EACH ROW EXECUTE FUNCTION iof_settings_changed();

CREATE TRIGGER settings_version_disabled_flags_update AFTER UPDATE ON disabled_flags
    FOR EACH ROW EXECUTE FUNCTION iof_settings_changed();

CREATE TRIGGER settings_version_disabled_flags_delete AFTER DELETE ON disabled_flags
    FOR EACH ROW EXECUTE FUNCTION iof_settings_changed();

CREATE TRIGGER settings_version_frozen_flags_insert AFTER INSERT ON frozen_flags
    FOR EACH ROW EXECUTE FUNCTION iof_settings_changed();

CREATE TRIGGER settings_version_frozen_flags_update AFTER UPDATE ON frozen_flags
    FOR EACH ROW EXECUTE FUNCTION iof_settings_changed();

CREATE TRIGGER settings_version_frozen_flags_delete AFTER DELETE ON frozen_flags
    FOR EACH ROW EXECUTE FUNCTION iof_settings_changed();

CREATE TRIGGER settings_version_groups_update AFTER UPDATE ON groups
    FOR EACH ROW EXECUTE FUNCTION iof_settings_changed();

CREATE TRIGGER settings_version_groups_delete AFTER DELETE ON groups
    FOR EACH ROW EXECUTE FUNCTION iof_settings_changed();

CREATE TRIGGER settings_version_group_conditions_insert AFTER INSERT ON group_conditions
    FOR EACH ROW EXECUTE FUNCTION iof_condition_changed();

CREATE TRIGGER settings_version_group_conditions_update AFTER UPDATE ON group_conditions
    FOR EACH ROW EXECUTE FUNCTION iof_condition_changed();

CREATE TRIGGER settings_version_group_conditions_delete AFTER DELETE ON group_conditions
    FOR EACH ROW EXECUTE FUNCTION iof_condition_changed();

CREATE TRIGGER settings_version_standing_exclusions_insert AFTER INSERT ON standing_exclusions
    FOR EACH ROW EXECUTE FUNCTION iof_settings_changed();

CREATE TRIGGER settings_version_standing_exclusions_update AFTER UPDATE ON standing_exclusions
    FOR EACH ROW EXECUTE FUNCTION iof_settings_changed();

CREATE TRIGGER settings_version_standing_exclusions_delete AFTER DELETE ON standing_exclusions
    FOR EACH ROW EXECUTE FUNCTION iof_settings_changed();

CREATE TRIGGER settings_version_field_definitions_insert AFTER INSERT ON field_definitions
    FOR EACH ROW EXECUTE FUNCTION iof_settings_changed();

CREATE TRIGGER settings_version_field_definitions_update AFTER UPDATE ON field_definitions
    FOR EACH ROW EXECUTE FUNCTION iof_settings_changed();

CREATE TRIGGER settings_version_field_definitions_delete AFTER DELETE ON field_definitions
    FOR EACH ROW EXECUTE FUNCTION iof_settings_changed();

CREATE TRIGGER settings_version_api_keys_insert AFTER INSERT ON api_keys
    FOR EACH ROW EXECUTE FUNCTION iof_settings_changed();

CREATE TRIGGER settings_version_api_keys_update AFTER UPDATE OF id, project, name, kind, fingerprint, revoked_at ON api_keys
    FOR EACH ROW EXECUTE FUNCTION iof_settings_changed();

CREATE TRIGGER settings_version_api_keys_delete AFTER DELETE ON api_keys
    FOR EACH ROW EXECUTE FUNCTION iof_settings_changed();

-- A check-in reads its device's own settings alone.
CREATE INDEX settings_device ON settings (project, scope_id) WHERE scope = 'device';
