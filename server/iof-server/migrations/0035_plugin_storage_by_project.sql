-- A plugin's storage is held by project, so a rename takes a project's keys with it, and a
-- waiting event names its project, so it is delivered under the project's name of the time
-- (IOF-200, IOF-386, design/plugins.md, "Storage"). A key with no project is the plugin's
-- across the install, as every key from before is: no plugin moves them.

CREATE TABLE new_plugin_storage (
    plugin  INTEGER NOT NULL REFERENCES plugins (id) ON DELETE CASCADE,
    key     TEXT NOT NULL,
    value   BLOB NOT NULL,
    -- The project that holds the key, or NULL for the install.
    project TEXT REFERENCES projects (name)
) STRICT;

INSERT INTO new_plugin_storage (plugin, key, value)
    SELECT plugin, key, value FROM plugin_storage;
DROP TABLE plugin_storage;
ALTER TABLE new_plugin_storage RENAME TO plugin_storage;

-- No project is named '', so the install's keys are told from every project's.
CREATE UNIQUE INDEX plugin_storage_key ON plugin_storage (plugin, coalesce(project, ''), key);

ALTER TABLE plugin_events ADD COLUMN project TEXT REFERENCES projects (name);

UPDATE plugin_events SET project = json_extract(body, '$.project')
    WHERE json_extract(body, '$.project') IN (SELECT name FROM projects);
