-- What was called killing a flag is called disabling it, and lifting the kill enabling it:
-- requirements/iof/decisions/2026-12-14-disable-and-enable.md. Every name of it that is
-- stored is renamed, so that nothing reads an old one as a name it does not know.

ALTER TABLE kills RENAME TO disabled_flags;
ALTER TABLE disabled_flags RENAME COLUMN killed_by TO disabled_by;
ALTER TABLE disabled_flags RENAME COLUMN killed_at TO disabled_at;

-- A role's permissions and an endpoint's events are arrays of names the server gives.
UPDATE roles SET permissions = replace(permissions, '"flags.kill"', '"flags.disable"');
UPDATE webhooks SET events = replace(replace(events,
    '"flag.killed"', '"flag.disabled"'), '"flag.kill_lifted"', '"flag.enabled"');

-- Deliveries, those still to be made among them. The server wrote each body in this order.
UPDATE webhook_deliveries SET type = 'flag.disabled',
    body = replace(body, '"type":"flag.killed","created_at":', '"type":"flag.disabled","created_at":')
    WHERE type = 'flag.killed';
UPDATE webhook_deliveries SET type = 'flag.enabled',
    body = replace(body, '"type":"flag.kill_lifted","created_at":', '"type":"flag.enabled","created_at":')
    WHERE type = 'flag.kill_lifted';

UPDATE plugins SET grants = json_set(grants, '$.events', json(replace(replace(
        json_extract(grants, '$.events'),
        '"flag.killed"', '"flag.disabled"'), '"flag.kill_lifted"', '"flag.enabled"')))
    WHERE json_extract(grants, '$.events') IS NOT NULL;

-- A plugin built before this knows only the old names, so it would not see that a flag is
-- disabled. One that is on stops, as one that fails does, until it is installed again.
DELETE FROM plugin_events WHERE plugin IN (SELECT id FROM plugins WHERE enabled = 1);
DELETE FROM plugin_timers WHERE plugin IN (SELECT id FROM plugins WHERE enabled = 1);
UPDATE plugins SET status = '[]', failed_at = unixepoch() * 1000, failure =
        'it was built for version 0.2.0 of the plugin interface, and this server has 0.3.x: install a version built for that'
    WHERE enabled = 1 AND failure IS NULL;

-- The change logs, so that an entry is found and read by the names of now.
UPDATE change_log SET action = 'disable_flag' WHERE action = 'kill';
UPDATE change_log SET action = 'enable_flag' WHERE action = 'lift_kill';
UPDATE change_log SET detail = json_set(detail, '$.permissions', json(replace(
        json_extract(detail, '$.permissions'), '"flags.kill"', '"flags.disable"')))
    WHERE action IN ('create_role', 'set_role')
        AND json_extract(detail, '$.permissions') IS NOT NULL;
UPDATE change_log SET detail = json_set(detail, '$.events', json(replace(replace(
        json_extract(detail, '$.events'),
        '"flag.killed"', '"flag.disabled"'), '"flag.kill_lifted"', '"flag.enabled"')))
    WHERE action IN ('create_webhook', 'set_webhook')
        AND json_extract(detail, '$.events') IS NOT NULL;
UPDATE change_log SET detail = json_set(detail, '$.change.type', 'flag.enabled')
    WHERE action IN ('deny_change', 'hook_unanswered')
        AND json_extract(detail, '$.change.type') = 'flag.kill_lifted';
UPDATE change_log SET detail = replace(detail, '{"action":"kill","flag":', '{"action":"disable_flag","flag":')
    WHERE action = 'import';
UPDATE install_log SET detail = json_set(detail, '$.grant.events', json(replace(replace(
        json_extract(detail, '$.grant.events'),
        '"flag.killed"', '"flag.disabled"'), '"flag.kill_lifted"', '"flag.enabled"')))
    WHERE action = 'set_plugin_grant' AND json_extract(detail, '$.grant.events') IS NOT NULL;
