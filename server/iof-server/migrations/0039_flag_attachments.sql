-- The data plugins attach to flags (IOF-403, design/plugins.md, "Attachments"): one row for
-- each flag, plugin and attachment, with the value as it was given, as JSON. A flag
-- template's are in its body. Removing the flag or the plugin removes them.
CREATE TABLE flag_attachments (
    project TEXT NOT NULL,
    flag    TEXT NOT NULL,
    plugin  TEXT NOT NULL,
    name    TEXT NOT NULL,
    value   TEXT NOT NULL CHECK (json_valid(value)),
    PRIMARY KEY (project, flag, plugin, name),
    FOREIGN KEY (project, flag) REFERENCES flags (project, name) ON DELETE CASCADE,
    FOREIGN KEY (plugin) REFERENCES plugins (name) ON DELETE CASCADE
) STRICT;
