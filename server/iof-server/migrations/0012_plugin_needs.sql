-- A plugin declares the memory and time it needs, and the install may cap them:
-- design/plugins/v1.2.md.

-- What the component declared. A plugin installed before it declared anything has the
-- limits it was given as its needs.
ALTER TABLE plugins ADD COLUMN declared_memory_bytes INTEGER NOT NULL DEFAULT 0;
ALTER TABLE plugins ADD COLUMN declared_call_timeout_ms INTEGER NOT NULL DEFAULT 0;
UPDATE plugins SET declared_memory_bytes = memory_bytes, declared_call_timeout_ms = call_timeout_ms;

-- What its calls used since it was last turned on or changed.
ALTER TABLE plugins ADD COLUMN peak_memory_bytes INTEGER NOT NULL DEFAULT 0;
ALTER TABLE plugins ADD COLUMN slowest_call_ms INTEGER NOT NULL DEFAULT 0;

-- The most memory and call time an install admin allows any plugin, set in the
-- configuration file. A NULL has no maximum: IoF sets none.
CREATE TABLE plugin_maximum (
    id              INTEGER PRIMARY KEY CHECK (id = 1),
    memory_bytes    INTEGER CHECK (memory_bytes > 0),
    call_timeout_ms INTEGER CHECK (call_timeout_ms > 0)
) STRICT;

INSERT INTO plugin_maximum (id) VALUES (1);
