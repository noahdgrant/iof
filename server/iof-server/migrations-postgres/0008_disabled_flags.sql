-- As migrations/0023_disabled_flags.sql, which says why.

ALTER TABLE kills RENAME TO disabled_flags;
ALTER TABLE disabled_flags RENAME COLUMN killed_by TO disabled_by;
ALTER TABLE disabled_flags RENAME COLUMN killed_at TO disabled_at;
ALTER TABLE disabled_flags RENAME CONSTRAINT kills_pkey TO disabled_flags_pkey;
ALTER TABLE disabled_flags RENAME CONSTRAINT kills_project_flag_fkey TO disabled_flags_project_flag_fkey;

UPDATE roles SET permissions = replace(permissions, '"flags.kill"', '"flags.disable"');
UPDATE webhooks SET events = replace(replace(events,
    '"flag.killed"', '"flag.disabled"'), '"flag.kill_lifted"', '"flag.enabled"');

UPDATE webhook_deliveries SET type = 'flag.disabled',
    body = replace(body, '"type":"flag.killed","created_at":', '"type":"flag.disabled","created_at":')
    WHERE type = 'flag.killed';
UPDATE webhook_deliveries SET type = 'flag.enabled',
    body = replace(body, '"type":"flag.kill_lifted","created_at":', '"type":"flag.enabled","created_at":')
    WHERE type = 'flag.kill_lifted';

UPDATE plugins SET grants = jsonb_set(grants::jsonb, '{events}', replace(replace(
        grants::json ->> 'events',
        '"flag.killed"', '"flag.disabled"'), '"flag.kill_lifted"', '"flag.enabled"')::jsonb)::text
    WHERE grants::json ->> 'events' IS NOT NULL;

DELETE FROM plugin_events WHERE plugin IN (SELECT id FROM plugins WHERE enabled = 1);
DELETE FROM plugin_timers WHERE plugin IN (SELECT id FROM plugins WHERE enabled = 1);
UPDATE plugins SET status = '[]', failed_at = (extract(epoch FROM now()) * 1000)::bigint, failure =
        'it was built for version 0.2.0 of the plugin interface, and this server has 0.3.x: install a version built for that'
    WHERE enabled = 1 AND failure IS NULL;

UPDATE change_log SET action = 'disable_flag' WHERE action = 'kill';
UPDATE change_log SET action = 'enable_flag' WHERE action = 'lift_kill';
UPDATE change_log SET detail = jsonb_set(detail::jsonb, '{permissions}', replace(
        detail::json ->> 'permissions', '"flags.kill"', '"flags.disable"')::jsonb)::text
    WHERE action IN ('create_role', 'set_role') AND detail::json ->> 'permissions' IS NOT NULL;
UPDATE change_log SET detail = jsonb_set(detail::jsonb, '{events}', replace(replace(
        detail::json ->> 'events',
        '"flag.killed"', '"flag.disabled"'), '"flag.kill_lifted"', '"flag.enabled"')::jsonb)::text
    WHERE action IN ('create_webhook', 'set_webhook') AND detail::json ->> 'events' IS NOT NULL;
UPDATE change_log SET detail = jsonb_set(detail::jsonb, '{change,type}', '"flag.enabled"')::text
    WHERE action IN ('deny_change', 'hook_unanswered')
        AND detail::json #>> '{change,type}' = 'flag.kill_lifted';
UPDATE change_log SET detail = replace(detail, '{"action":"kill","flag":', '{"action":"disable_flag","flag":')
    WHERE action = 'import';
UPDATE install_log SET detail = jsonb_set(detail::jsonb, '{grant,events}', replace(replace(
        detail::json #>> '{grant,events}',
        '"flag.killed"', '"flag.disabled"'), '"flag.kill_lifted"', '"flag.enabled"')::jsonb)::text
    WHERE action = 'set_plugin_grant' AND detail::json #>> '{grant,events}' IS NOT NULL;
