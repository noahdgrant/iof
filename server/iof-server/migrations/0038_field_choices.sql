-- The values a field may take, when its definition lists them: design/fields.md, "Choices"
-- (IOF-401). A JSON array of text, in the order the admin gave it, or NULL for any value.

-- Only a field whose values an operator sets takes choices: IoF does not choose what a
-- device reports, the connector sends or a plugin supplies.
ALTER TABLE field_definitions ADD COLUMN choices TEXT
    CHECK (choices IS NULL OR (reported = 0 AND connector = 0 AND plugin = 0));
