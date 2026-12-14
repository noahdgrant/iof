-- As migrations/0021_change_log_flag.sql.
CREATE INDEX change_log_flag ON change_log (project, (
    CASE action WHEN 'create_flag' THEN json_extract(detail, '$.name')
        ELSE json_extract(detail, '$.flag') END), id);

CREATE TABLE change_log_flags (
    project TEXT COLLATE "C" NOT NULL,
    flag    TEXT COLLATE "C" NOT NULL,
    entry   BIGINT NOT NULL REFERENCES change_log (id) ON DELETE CASCADE,
    PRIMARY KEY (project, flag, entry)
);
INSERT INTO change_log_flags (project, flag, entry)
    SELECT DISTINCT t.project, named.value, t.id
    FROM change_log t CROSS JOIN json_each(t.detail, '$.flags') named
    WHERE t.action = 'import';
