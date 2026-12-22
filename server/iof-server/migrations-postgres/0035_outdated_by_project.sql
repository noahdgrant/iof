-- What a freeze makes outdated is kept by project, so a freeze in one project has no other
-- project's check-ins decide again. Each project starts from the install's. See
-- design/server/decisions/2026-12-21-turns-by-project-and-refusing-overload.md.
ALTER TABLE projects ADD COLUMN outdated_through BIGINT NOT NULL DEFAULT 0;
UPDATE projects SET outdated_through = (SELECT outdated_through FROM meta);
ALTER TABLE meta DROP COLUMN outdated_through;
