-- As migrations/0030_templates_required.sql, which says why.
ALTER TABLE projects ADD COLUMN templates_required BIGINT NOT NULL DEFAULT 0
    CHECK (templates_required IN (0, 1));
