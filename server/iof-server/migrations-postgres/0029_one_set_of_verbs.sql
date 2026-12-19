-- An action is named with one verb of the web UI design's list, and the names that used a verb
-- it replaces are renamed: design/ui/decisions/2026-12-18-one-set-of-verbs.md. Every stored
-- name is renamed, so that an entry is found and read by the names of now.

-- The change logs' entries.
UPDATE change_log SET action = 'delete_device' WHERE action = 'remove_device';
UPDATE change_log SET action = 'delete_group' WHERE action = 'remove_group';
UPDATE change_log SET action = 'delete_plugin' WHERE action = 'remove_plugin';
UPDATE change_log SET action = 'upgrade_plugin' WHERE action = 'update_plugin';
UPDATE change_log SET action = 'edit_team' WHERE action = 'update_team';
UPDATE change_log SET action = 'edit_role' WHERE action = 'set_role';
UPDATE change_log SET action = 'edit_webhook' WHERE action = 'set_webhook';
UPDATE change_log SET action = 'edit_decision_hook' WHERE action = 'set_decision_hook';
UPDATE change_log SET action = 'edit_flag_template' WHERE action = 'set_flag_template';
UPDATE install_log SET action = 'delete_device' WHERE action = 'remove_device';
UPDATE install_log SET action = 'delete_group' WHERE action = 'remove_group';
UPDATE install_log SET action = 'delete_plugin' WHERE action = 'remove_plugin';
UPDATE install_log SET action = 'upgrade_plugin' WHERE action = 'update_plugin';
UPDATE install_log SET action = 'edit_team' WHERE action = 'update_team';
UPDATE install_log SET action = 'edit_role' WHERE action = 'set_role';
UPDATE install_log SET action = 'edit_webhook' WHERE action = 'set_webhook';
UPDATE install_log SET action = 'edit_decision_hook' WHERE action = 'set_decision_hook';
UPDATE install_log SET action = 'edit_flag_template' WHERE action = 'set_flag_template';

-- The names an entry's detail gives: a change an import made, and a change a decision hook
-- denied or did not answer, by its action, and the rollout schedules plugin's action. The
-- server writes each detail with no space after a colon.
UPDATE change_log SET detail = replace(replace(replace(replace(replace(replace(replace(replace(replace(replace(detail,
        '"action":"remove_device"', '"action":"delete_device"'),
        '"action":"remove_group"', '"action":"delete_group"'),
        '"action":"remove_plugin"', '"action":"delete_plugin"'),
        '"action":"update_plugin"', '"action":"upgrade_plugin"'),
        '"action":"update_team"', '"action":"edit_team"'),
        '"action":"set_role"', '"action":"edit_role"'),
        '"action":"set_webhook"', '"action":"edit_webhook"'),
        '"action":"set_decision_hook"', '"action":"edit_decision_hook"'),
        '"action":"set_flag_template"', '"action":"edit_flag_template"'),
        '"action":"change_group_devices"', '"action":"edit_group_devices"')
    WHERE action IN ('import', 'deny_change', 'hook_unanswered');
UPDATE change_log SET detail = replace(detail,
        '"action":"schedule-template-remove"', '"action":"schedule-template-delete"')
    WHERE action = 'plugin_action';
