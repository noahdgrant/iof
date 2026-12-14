-- A device may have field values before its first check-in: design/import.md. The SQLite
-- file is migrations/0020_fields_before_check_in.sql.
ALTER TABLE device_fields DROP CONSTRAINT device_fields_project_device_id_fkey;
