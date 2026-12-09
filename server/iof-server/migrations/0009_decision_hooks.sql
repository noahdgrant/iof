-- Decision hooks: the services asked before a change that can turn a flag on takes effect:
-- design/decision-hooks/v1.md.

CREATE TABLE decision_hooks (
    id           INTEGER PRIMARY KEY AUTOINCREMENT,
    project      TEXT NOT NULL REFERENCES projects (name),
    url          TEXT NOT NULL,
    -- The signing key. IoF needs it for each question, so it is stored as it is.
    secret       BLOB NOT NULL CHECK (length(secret) = 32),
    -- Both are the operator's, with no default.
    timeout_ms   INTEGER NOT NULL CHECK (timeout_ms > 0),
    on_no_answer TEXT NOT NULL CHECK (on_no_answer IN ('allow', 'deny')),
    created_at   INTEGER NOT NULL,
    -- A registration sent twice must not make a second hook.
    UNIQUE (project, url)
) STRICT;
