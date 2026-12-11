-- Whether the agent confirmed a flag by the firmware developer's condition: design/server/decisions/2026-12-10-confirm-by-condition.md.
-- The SQLite file is migrations/0018_confirmed_by_condition.sql.

ALTER TABLE device_flags ADD COLUMN confirmed_by_condition BIGINT NOT NULL DEFAULT 0
    CHECK (confirmed_by_condition IN (0, 1));
