-- The devices that report one flag in one state, such as those that reverted it, are found
-- without reading every device's flags: design/server.md, "A flag's reverts".
CREATE INDEX device_flags_by_state ON device_flags (project, flag, state);
