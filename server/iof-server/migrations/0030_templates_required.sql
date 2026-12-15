-- Whether a project requires every new flag to be created from a flag template:
-- design/templates.md. A new project does not.
ALTER TABLE projects ADD COLUMN templates_required INTEGER NOT NULL DEFAULT 0
    CHECK (templates_required IN (0, 1));
