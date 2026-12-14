-- As migrations/0021_change_log_flag.sql.
CREATE INDEX change_log_flag ON change_log (project, (
    CASE action WHEN 'create_flag' THEN json_extract(detail, '$.name')
        ELSE json_extract(detail, '$.flag') END), id);

-- The imports, each of which names its flags in a list. They are few beside the rest.
CREATE INDEX change_log_import ON change_log (project, id) WHERE action = 'import';
