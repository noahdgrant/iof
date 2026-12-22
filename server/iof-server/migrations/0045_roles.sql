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
