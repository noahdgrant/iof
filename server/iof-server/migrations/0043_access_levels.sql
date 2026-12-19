-- Four access levels in place of roles and limits (IOF-233, IOF-171 to IOF-175, IOF-161):
-- requirements/iof/decisions/2026-12-19-four-access-levels.md. Each key, person's access
-- and plugin grant takes the level nearest its old role and limits that grants no more
-- than it had: a limit to groups can't be kept, so it becomes a viewer; an admin limited
-- to its own flags and an operator become members; an admin with no limits becomes a
-- project admin; a viewer and a custom role become viewers. No role stays no level. Custom
-- roles, the limits and the install admin's name go.

ALTER TABLE api_keys ADD COLUMN level TEXT
    CHECK (level IN ('viewer', 'member', 'project_admin'));
UPDATE api_keys SET level = CASE
    WHEN role IS NULL THEN NULL
    WHEN groups IS NOT NULL THEN 'viewer'
    WHEN role = 'admin' AND own_flags = 0 THEN 'project_admin'
    WHEN role IN ('admin', 'operator') THEN 'member'
    ELSE 'viewer' END;
ALTER TABLE api_keys DROP COLUMN role;
ALTER TABLE api_keys DROP COLUMN groups;
ALTER TABLE api_keys DROP COLUMN own_flags;
ALTER TABLE api_keys RENAME COLUMN install_admin TO system_admin;

ALTER TABLE person_access ADD COLUMN level TEXT
    CHECK (level IN ('viewer', 'member', 'project_admin'));
UPDATE person_access SET level = CASE
    WHEN role IS NULL THEN NULL
    WHEN groups IS NOT NULL THEN 'viewer'
    WHEN role = 'admin' AND own_flags = 0 THEN 'project_admin'
    WHEN role IN ('admin', 'operator') THEN 'member'
    ELSE 'viewer' END;
ALTER TABLE person_access DROP COLUMN role;
ALTER TABLE person_access DROP COLUMN groups;
ALTER TABLE person_access DROP COLUMN own_flags;

ALTER TABLE people RENAME COLUMN install_admin TO system_admin;

UPDATE plugins SET grants = json_remove(json_set(grants, '$.level', CASE
    WHEN json_extract(grants, '$.role') IS NULL THEN NULL
    WHEN json_extract(grants, '$.groups') IS NOT NULL THEN 'viewer'
    WHEN json_extract(grants, '$.role') = 'admin'
        AND coalesce(json_extract(grants, '$.own_flags'), 0) = 0 THEN 'project_admin'
    WHEN json_extract(grants, '$.role') IN ('admin', 'operator') THEN 'member'
    ELSE 'viewer' END), '$.role', '$.groups', '$.own_flags')
    WHERE json_type(grants, '$.role') IS NOT NULL OR json_type(grants, '$.groups') IS NOT NULL
        OR json_type(grants, '$.own_flags') IS NOT NULL;

DROP TABLE roles;
