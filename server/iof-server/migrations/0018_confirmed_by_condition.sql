-- Whether the agent confirmed a flag by the firmware developer's condition: design/server/decisions/2026-12-10-confirm-by-condition.md.

ALTER TABLE device_flags ADD COLUMN confirmed_by_condition INTEGER NOT NULL DEFAULT 0
    CHECK (confirmed_by_condition IN (0, 1));
