-- As migrations/0019_plugin_given_limits.sql. A NULL is a limit nobody gave.
ALTER TABLE plugins ADD COLUMN given_memory_bytes BIGINT CHECK (given_memory_bytes > 0);
ALTER TABLE plugins ADD COLUMN given_call_timeout_ms BIGINT CHECK (given_call_timeout_ms > 0);

UPDATE plugins SET given_memory_bytes = memory_bytes WHERE memory_bytes <> declared_memory_bytes;
UPDATE plugins SET given_call_timeout_ms = call_timeout_ms
    WHERE call_timeout_ms <> declared_call_timeout_ms;
