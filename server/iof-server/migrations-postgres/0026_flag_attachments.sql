-- The data plugins attach to flags (IOF-403, design/plugins.md, "Attachments"): one row for
-- each flag, plugin and attachment, with the value as it was given, as JSON. A flag
-- template's are in its body. Removing the flag or the plugin removes them.
CREATE TABLE flag_attachments (
    project TEXT COLLATE "C" NOT NULL,
    flag    TEXT COLLATE "C" NOT NULL,
    plugin  TEXT COLLATE "C" NOT NULL,
    name    TEXT COLLATE "C" NOT NULL,
    value   TEXT COLLATE "C" NOT NULL CHECK (value IS JSON),
    PRIMARY KEY (project, flag, plugin, name),
    FOREIGN KEY (project, flag) REFERENCES flags (project, name) ON DELETE CASCADE
        DEFERRABLE INITIALLY IMMEDIATE,
    FOREIGN KEY (plugin) REFERENCES plugins (name) ON DELETE CASCADE
        DEFERRABLE INITIALLY IMMEDIATE
);
