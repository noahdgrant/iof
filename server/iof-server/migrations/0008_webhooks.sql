-- Webhook endpoints and the queue of what each is to be told: design/webhooks/v1.md.

CREATE TABLE webhooks (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    project    TEXT NOT NULL REFERENCES projects (name),
    url        TEXT NOT NULL,
    events     TEXT NOT NULL CHECK (json_valid(events) AND json_type(events) = 'array'),
    -- The signing key. IoF needs it at each delivery, so it is stored as it is.
    secret     BLOB NOT NULL CHECK (length(secret) = 32),
    created_at INTEGER NOT NULL,
    -- Nothing is sent to an endpoint whose last attempt failed until this time.
    held_until INTEGER NOT NULL DEFAULT 0,
    -- A registration sent twice must not make a second endpoint. Its index also serves
    -- the reads of one project's endpoints.
    UNIQUE (project, url)
) STRICT;

CREATE TABLE webhook_deliveries (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    webhook         INTEGER NOT NULL REFERENCES webhooks (id) ON DELETE CASCADE,
    event_id        TEXT NOT NULL,
    type            TEXT NOT NULL,
    body            TEXT NOT NULL,
    created_at      INTEGER NOT NULL,
    state           TEXT NOT NULL DEFAULT 'pending' CHECK (state IN ('pending', 'delivered', 'failed')),
    attempts        INTEGER NOT NULL DEFAULT 0,
    next_attempt_at INTEGER NOT NULL,
    last_attempt_at INTEGER,
    response_status INTEGER,
    error           TEXT
) STRICT;

CREATE INDEX webhook_deliveries_queue ON webhook_deliveries (webhook, state, next_attempt_at);
CREATE INDEX webhook_deliveries_finished ON webhook_deliveries (state, last_attempt_at);
