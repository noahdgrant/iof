-- A plugin's storage is held by project, so a rename takes a project's keys with it, and a
-- waiting event names its project, so it is delivered under the project's name of the time
-- (IOF-200, IOF-386, design/plugins.md, "Storage"). A key with no project is the plugin's
-- across the install, as every key from before is: no plugin moves them. The references
-- wait for the end of a rename's transaction, as every other does (0020).

ALTER TABLE plugin_storage DROP CONSTRAINT plugin_storage_pkey;

ALTER TABLE plugin_storage ADD COLUMN project TEXT COLLATE "C"
    REFERENCES projects (name) DEFERRABLE INITIALLY IMMEDIATE;

-- No project is named '', so the install's keys are told from every project's.
CREATE UNIQUE INDEX plugin_storage_key ON plugin_storage (plugin, coalesce(project, ''), key);

ALTER TABLE plugin_events ADD COLUMN project TEXT COLLATE "C"
    REFERENCES projects (name) DEFERRABLE INITIALLY IMMEDIATE;

UPDATE plugin_events SET project = json_extract(body, '$.project')
    WHERE json_extract(body, '$.project') IN (SELECT name FROM projects);
