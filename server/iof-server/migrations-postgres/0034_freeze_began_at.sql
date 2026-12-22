-- A freeze that never took effect is found by when it began, as its number is no longer the
-- time: design/server/decisions/2026-12-21-turns-by-project-and-refusing-overload.md. Until
-- now a freeze's number was at least the time it began.
ALTER TABLE loose_freezes ADD COLUMN began_at BIGINT NOT NULL DEFAULT 0;
UPDATE loose_freezes SET began_at = number;
