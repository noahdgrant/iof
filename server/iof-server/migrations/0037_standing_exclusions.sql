-- A project's standing exclusions: groups that every flag of the project is off for, before
-- a freeze, a closing as kept and every setting (design/server.md, "Standing exclusions").
-- A group that is one can't be removed, so the reference has no cascade.
CREATE TABLE standing_exclusions (
    project    TEXT NOT NULL,
    group_name TEXT NOT NULL,
    why        TEXT NOT NULL,
    added_by   TEXT NOT NULL,
    added_at   INTEGER NOT NULL,
    PRIMARY KEY (project, group_name),
    FOREIGN KEY (project, group_name) REFERENCES groups (project, name)
) STRICT;
