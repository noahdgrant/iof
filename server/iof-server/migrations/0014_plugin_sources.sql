-- Plugins installed from a URL, and publisher signatures: design/plugin-sources/v1.md.

-- Where a plugin came from, and what its publisher signed. A file install has no source,
-- and an unsigned one no version, key or signature.
ALTER TABLE plugins ADD COLUMN source TEXT;
ALTER TABLE plugins ADD COLUMN version TEXT;
-- The publisher's key, as the base64 line of its minisign.pub.
ALTER TABLE plugins ADD COLUMN publisher_key TEXT;
ALTER TABLE plugins ADD COLUMN signature TEXT;

-- What each plugin's [[plugins]] entry last applied, as JSON, so a start takes up an entry
-- only when what it names has changed. It is apart from `plugins`, so that a plugin removed
-- and installed again by an install admin stands.
CREATE TABLE plugin_entries (
    name    TEXT PRIMARY KEY,
    applied TEXT NOT NULL
) STRICT;

-- The publishers an install admin trusts. IoF's own key is built into the server and has no
-- row. A removed key keeps its row, so a [[publishers]] entry does not bring it back.
CREATE TABLE publishers (
    id          INTEGER PRIMARY KEY,
    name        TEXT NOT NULL,
    key         TEXT NOT NULL,
    fingerprint TEXT NOT NULL UNIQUE,
    removed     INTEGER NOT NULL DEFAULT 0 CHECK (removed IN (0, 1))
) STRICT;

CREATE UNIQUE INDEX publishers_name ON publishers (name) WHERE removed = 0;

-- Whether a file install needs a signature too, set in the configuration file.
ALTER TABLE plugin_maximum
    ADD COLUMN require_signatures INTEGER NOT NULL DEFAULT 0 CHECK (require_signatures IN (0, 1));
