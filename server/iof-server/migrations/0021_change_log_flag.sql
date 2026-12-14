-- Finds the entries about one flag, and the last of them, without reading the whole log.
-- The server asks in these very words: ABOUT_FLAG in src/api.rs.
CREATE INDEX change_log_flag ON change_log (project, (
    CASE action WHEN 'create_flag' THEN json_extract(detail, '$.name')
        ELSE json_extract(detail, '$.flag') END), id);

-- The flags each import changed, whose one entry names them in a list. An entry can be as
-- large as a fleet, so nobody who asks about a flag reads it.
CREATE TABLE change_log_flags (
    project TEXT NOT NULL,
    flag    TEXT NOT NULL,
    entry   INTEGER NOT NULL REFERENCES change_log (id) ON DELETE CASCADE,
    PRIMARY KEY (project, flag, entry)
) STRICT;
INSERT INTO change_log_flags (project, flag, entry)
    SELECT DISTINCT t.project, named.value, t.id
    FROM change_log t CROSS JOIN json_each(t.detail, '$.flags') named
    WHERE t.action = 'import';
