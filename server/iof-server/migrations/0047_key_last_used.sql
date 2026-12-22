-- When a key last made a call, in Unix milliseconds, or NULL until its first. A key's page
-- shows it (design/ui.md); the server writes it at most once a minute for a key.
ALTER TABLE api_keys ADD COLUMN last_used_at INTEGER;

-- A key's page and a person's page read the change log of one holder by its ID.
CREATE INDEX change_log_holder ON change_log (project, by_kind, by_id);
