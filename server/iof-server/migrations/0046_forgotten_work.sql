-- How often a plugin's queued work was forgotten, as it failed or was turned off, and the
-- count each event was queued at. An event a check-in queues after the plugin's work was
-- forgotten, having read the plugin as on, carries the count from before and is dropped as
-- it is delivered: design/server/decisions/2026-12-21-turns-by-project-and-refusing-overload.md.
ALTER TABLE plugins ADD COLUMN forgotten INTEGER NOT NULL DEFAULT 0;
ALTER TABLE plugin_events ADD COLUMN forgotten INTEGER NOT NULL DEFAULT 0;
