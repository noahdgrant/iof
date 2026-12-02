-- Each operator has their own key (IOF-41): no two live keys share a name, so each live
-- name has one holder. A revoked key's name can be used again, so the same name in the
-- change log can belong to different holders at different times.
CREATE UNIQUE INDEX api_keys_live_name ON api_keys (name) WHERE revoked_at IS NULL;
