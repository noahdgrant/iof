-- People who sign in to the web UI with OIDC, their sessions, and sign-ins under way:
-- design/ui/v1.md, "Sign-in".

-- One row per person, known by the issuer and subject of their ID token. The role and
-- groups are those of an operator key (0003_roles.sql). With access_from 'provider' each
-- sign-in sets them from the identity provider's groups; with 'iof' an admin sets them.
CREATE TABLE people (
    id            INTEGER PRIMARY KEY,
    issuer        TEXT NOT NULL,
    subject       TEXT NOT NULL,
    name          TEXT NOT NULL,
    role          TEXT CHECK (role IN ('viewer', 'operator', 'admin')),
    groups        TEXT
        CHECK (groups IS NULL OR (json_valid(groups) AND json_type(groups) = 'array' AND json_array_length(groups) > 0)),
    access_from   TEXT NOT NULL CHECK (access_from IN ('iof', 'provider')),
    first_sign_in INTEGER NOT NULL,
    last_sign_in  INTEGER NOT NULL,
    UNIQUE (issuer, subject)
) STRICT;

-- The browser holds the session token; only its SHA-256 fingerprint is stored.
CREATE TABLE sessions (
    fingerprint BLOB PRIMARY KEY NOT NULL,
    person      INTEGER NOT NULL REFERENCES people (id) ON DELETE CASCADE,
    expires_at  INTEGER NOT NULL
) STRICT;

-- A sign-in sent to the provider and not yet back: its state, the nonce its ID token must
-- carry, and its PKCE verifier.
CREATE TABLE sign_ins (
    state      TEXT PRIMARY KEY NOT NULL,
    nonce      TEXT NOT NULL,
    verifier   TEXT NOT NULL,
    expires_at INTEGER NOT NULL
) STRICT;
