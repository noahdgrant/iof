-- The install records which project is the default, the one a call, key or page that names
-- none acts in, by the project and not by its name, so the default project can be renamed
-- (IOF-191, IOF-386, design/projects.md, "Renaming a project"). It is the one named
-- `default` that every install has had since the first migration.

ALTER TABLE projects ADD COLUMN is_default BIGINT NOT NULL DEFAULT 0
    CHECK (is_default IN (0, 1));

UPDATE projects SET is_default = 1 WHERE name = 'default';

CREATE UNIQUE INDEX projects_one_default ON projects (is_default) WHERE is_default = 1;
