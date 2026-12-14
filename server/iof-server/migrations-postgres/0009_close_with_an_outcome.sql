-- As migrations/0024_close_with_an_outcome.sql, which says why.

ALTER TABLE flags DROP CONSTRAINT flags_state_check;
UPDATE flags SET state = CASE state WHEN 'retired' THEN 'dropped' ELSE 'active' END;
ALTER TABLE flags ADD CONSTRAINT flags_state_check CHECK (state IN ('active', 'kept', 'dropped'));

ALTER TABLE flags ADD COLUMN declared BIGINT NOT NULL DEFAULT 0 CHECK (declared IN (0, 1));
UPDATE flags SET declared = 1;

CREATE TABLE deleted_flags (
    project    TEXT COLLATE "C" NOT NULL REFERENCES projects (name),
    name       TEXT COLLATE "C" NOT NULL,
    deleted_at BIGINT NOT NULL,
    PRIMARY KEY (project, name)
);

UPDATE roles SET permissions =
    replace(permissions, '"flags.delete"', '"flags.close","flags.delete"');
