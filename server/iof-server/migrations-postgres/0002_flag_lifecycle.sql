-- Flag lifecycle: design/lifecycle.md. The SQLite file is migrations/0016_flag_lifecycle.sql.

ALTER TABLE flags ADD COLUMN state TEXT COLLATE "C" NOT NULL DEFAULT 'active'
    CHECK (state IN ('active', 'made_default', 'deprecated', 'retired'));

-- When the flag moved to its state, in Unix milliseconds; NULL for one that never moved,
-- which has been active since it was made.
ALTER TABLE flags ADD COLUMN state_since BIGINT;
