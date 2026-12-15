-- What a new flag of a project starts with: design/templates.md.

-- `body` is the template as the API takes it. What it names is checked when it is written
-- and again when a flag is made from it, so nothing here references it.
CREATE TABLE flag_templates (
    project    TEXT NOT NULL REFERENCES projects (name),
    name       TEXT NOT NULL,
    body       TEXT NOT NULL CHECK (json_valid(body)),
    created_at INTEGER NOT NULL,
    PRIMARY KEY (project, name)
) STRICT;

-- The template each flag was made from, which stays after the template changes or goes.
ALTER TABLE flags ADD COLUMN template TEXT;
