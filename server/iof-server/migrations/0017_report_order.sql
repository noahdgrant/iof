-- What tells a late or repeated report from a new one (design/protocol.md, Over a poor
-- link): the take number of the last report recorded, and a digest of it.
ALTER TABLE devices ADD COLUMN report_take INTEGER;
ALTER TABLE devices ADD COLUMN report_digest BLOB;
