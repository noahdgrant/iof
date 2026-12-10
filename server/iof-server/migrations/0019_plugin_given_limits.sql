-- The limits an install admin gave in place of what a plugin declares, which an update
-- keeps. A NULL is a limit nobody gave: design/plugin-sources/v1.md.
ALTER TABLE plugins ADD COLUMN given_memory_bytes INTEGER CHECK (given_memory_bytes > 0);
ALTER TABLE plugins ADD COLUMN given_call_timeout_ms INTEGER CHECK (given_call_timeout_ms > 0);

-- Before this, only a limit that differs from the declared one is known to have been given.
UPDATE plugins SET given_memory_bytes = memory_bytes WHERE memory_bytes <> declared_memory_bytes;
UPDATE plugins SET given_call_timeout_ms = call_timeout_ms
    WHERE call_timeout_ms <> declared_call_timeout_ms;
