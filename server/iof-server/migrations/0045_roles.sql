-- The four access levels are called roles, and the member role is the editor
-- (requirements/iof/decisions/2026-12-22-roles-and-editors.md). Each key's and person's
-- `level`, and the `level` of a plugin's grant, becomes a `role`, and `member` becomes
-- `editor`.

ALTER TABLE api_keys ADD COLUMN role TEXT
    CHECK (role IN ('viewer', 'editor', 'project_admin'));
UPDATE api_keys SET role = CASE level WHEN 'member' THEN 'editor' ELSE level END;
ALTER TABLE api_keys DROP COLUMN level;

ALTER TABLE person_access ADD COLUMN role TEXT
    CHECK (role IN ('viewer', 'editor', 'project_admin'));
UPDATE person_access SET role = CASE level WHEN 'member' THEN 'editor' ELSE level END;
ALTER TABLE person_access DROP COLUMN level;

UPDATE plugins SET grants = json_remove(json_set(grants, '$.role',
    CASE json_extract(grants, '$.level') WHEN 'member' THEN 'editor'
        ELSE json_extract(grants, '$.level') END), '$.level')
    WHERE json_type(grants, '$.level') IS NOT NULL;

-- The change logs keep what each key, person and plugin was given under the new names too:
-- the role of a key made or changed and of a person's access, and the role in a plugin's
-- grant.
UPDATE change_log SET detail = json_remove(json_set(detail, '$.role',
    CASE json_extract(detail, '$.level') WHEN 'member' THEN 'editor'
        ELSE json_extract(detail, '$.level') END), '$.level')
    WHERE action IN ('create_key', 'set_key_access', 'set_person_access')
        AND json_type(detail, '$.level') IS NOT NULL;

UPDATE install_log SET detail = json_remove(json_set(detail, '$.grant.role',
    CASE json_extract(detail, '$.grant.level') WHEN 'member' THEN 'editor'
        ELSE json_extract(detail, '$.grant.level') END), '$.grant.level')
    WHERE action = 'set_plugin_grant' AND json_type(detail, '$.grant.level') IS NOT NULL;
