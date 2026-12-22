-- The four access levels are called roles, and the member role is the editor
-- (requirements/iof/decisions/2026-12-22-roles-and-editors.md). Each key's and person's
-- `level`, and the `level` of a plugin's grant, becomes a `role`, and `member` becomes
-- `editor`.

ALTER TABLE api_keys DROP CONSTRAINT api_keys_level_check;
UPDATE api_keys SET level = 'editor' WHERE level = 'member';
ALTER TABLE api_keys RENAME COLUMN level TO role;
ALTER TABLE api_keys ADD CONSTRAINT api_keys_role_check
    CHECK (role IN ('viewer', 'editor', 'project_admin'));

ALTER TABLE person_access DROP CONSTRAINT person_access_level_check;
UPDATE person_access SET level = 'editor' WHERE level = 'member';
ALTER TABLE person_access RENAME COLUMN level TO role;
ALTER TABLE person_access ADD CONSTRAINT person_access_role_check
    CHECK (role IN ('viewer', 'editor', 'project_admin'));

UPDATE plugins SET grants = (jsonb_set(grants::jsonb, '{role}',
    CASE WHEN grants::jsonb ->> 'level' = 'member' THEN '"editor"'::jsonb
        ELSE grants::jsonb -> 'level' END) - 'level')::text
    WHERE grants::jsonb ? 'level';

-- The change logs keep what each key, person and plugin was given under the new names too:
-- the role of a key made or changed and of a person's access, and the role in a plugin's
-- grant.
UPDATE change_log SET detail = (jsonb_set(detail::jsonb, '{role}',
    CASE WHEN detail::jsonb ->> 'level' = 'member' THEN '"editor"'::jsonb
        ELSE detail::jsonb -> 'level' END) - 'level')::text
    WHERE action IN ('create_key', 'set_key_access', 'set_person_access')
        AND detail::jsonb ? 'level';

UPDATE install_log SET detail = (jsonb_set(detail::jsonb, '{grant,role}',
    CASE WHEN detail::jsonb #>> '{grant,level}' = 'member' THEN '"editor"'::jsonb
        ELSE detail::jsonb #> '{grant,level}' END) #- '{grant,level}')::text
    WHERE action = 'set_plugin_grant' AND detail::jsonb -> 'grant' ? 'level';
