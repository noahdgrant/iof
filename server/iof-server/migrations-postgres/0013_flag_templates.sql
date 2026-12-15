-- As migrations/0027_flag_templates.sql, which says why.

CREATE TABLE flag_templates (
    project    TEXT COLLATE "C" NOT NULL REFERENCES projects (name),
    name       TEXT COLLATE "C" NOT NULL,
    body       TEXT COLLATE "C" NOT NULL CHECK (body IS JSON),
    created_at BIGINT NOT NULL,
    PRIMARY KEY (project, name)
);

ALTER TABLE flags ADD COLUMN template TEXT COLLATE "C";
