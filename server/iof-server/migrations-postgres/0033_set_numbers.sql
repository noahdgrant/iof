-- Set numbers come from a sequence, so check-ins that run at once take them without waiting
-- for each other: design/server/decisions/2026-12-21-turns-by-project-and-refusing-overload.md,
-- "Set numbers from a sequence on PostgreSQL". One number at a time, so they rise in the
-- order they are taken on every connection of every copy. It goes on from the greater of
-- the last number given and the clock in milliseconds, as SQLite floors each number by the
-- clock: an install made again over a lost database numbers its sets past those its devices
-- hold (design/protocol.md).
CREATE SEQUENCE set_numbers CACHE 1;
SELECT setval('set_numbers',
    greatest(last_set_number, (extract(epoch FROM clock_timestamp()) * 1000)::bigint), true)
FROM meta;
ALTER TABLE meta DROP COLUMN last_set_number;
