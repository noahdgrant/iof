-- Renaming a project moves every row that names it in one transaction (IOF-386,
-- design/projects.md, "Renaming a project"). A row and the rows that hang off it can't move
-- in one statement, so each reference may wait for the end of the transaction when it asks,
-- as SQLite's do. A reference made later is made DEFERRABLE too.

DO $$
DECLARE
    reference record;
BEGIN
    FOR reference IN
        SELECT conrelid::regclass AS on_table, conname
        FROM pg_constraint
        WHERE contype = 'f' AND NOT condeferrable
          AND connamespace = current_schema()::regnamespace
    LOOP
        EXECUTE format('ALTER TABLE %s ALTER CONSTRAINT %I DEFERRABLE INITIALLY IMMEDIATE',
                       reference.on_table, reference.conname);
    END LOOP;
END $$;
