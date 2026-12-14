-- Freezing a flag keeps it on the devices that have it on and gives it to no other:
-- design/freezing.md.

-- The frozen flags, who froze each and when. `number` is the number of the freeze.
CREATE TABLE frozen_flags (
    project   TEXT NOT NULL,
    flag      TEXT NOT NULL,
    number    INTEGER NOT NULL,
    frozen_by TEXT NOT NULL,
    frozen_at INTEGER NOT NULL,
    PRIMARY KEY (project, flag),
    FOREIGN KEY (project, flag) REFERENCES flags (project, name) ON DELETE CASCADE
) STRICT;

-- The devices each freeze keeps the flag on. Only the rows of a freeze that is in
-- `frozen_flags` count: they are written before it is, a part of the fleet at a time, and
-- cleared the same way once it has ended.
CREATE TABLE frozen_devices (
    project   TEXT NOT NULL,
    flag      TEXT NOT NULL,
    number    INTEGER NOT NULL,
    device_id TEXT NOT NULL,
    PRIMARY KEY (project, flag, number, device_id),
    FOREIGN KEY (project, flag) REFERENCES flags (project, name) ON DELETE CASCADE,
    FOREIGN KEY (project, device_id) REFERENCES devices (project, id) ON DELETE CASCADE
) STRICT, WITHOUT ROWID;
CREATE INDEX frozen_devices_device ON frozen_devices (project, device_id);

-- The freezes whose devices are being written, and those that ended and whose devices are
-- still to be cleared.
CREATE TABLE loose_freezes (
    number  INTEGER PRIMARY KEY,
    project TEXT NOT NULL,
    flag    TEXT NOT NULL,
    ended   INTEGER NOT NULL CHECK (ended IN (0, 1))
) STRICT;

-- The devices whose firmware version changed while a freeze was being written, which can put
-- them on the other side of the limits in their set.
CREATE TABLE loose_devices (
    number    INTEGER NOT NULL REFERENCES loose_freezes (number) ON DELETE CASCADE,
    project   TEXT NOT NULL,
    device_id TEXT NOT NULL,
    PRIMARY KEY (number, device_id),
    FOREIGN KEY (project, device_id) REFERENCES devices (project, id) ON DELETE CASCADE
) STRICT, WITHOUT ROWID;
CREATE INDEX loose_devices_device ON loose_devices (project, device_id);

-- Finds the sets stored while a freeze was being written.
CREATE INDEX device_sets_number ON device_sets (project, number);

-- A set with a number up to this that is not stored yet was decided before a freeze, so it
-- is decided again.
ALTER TABLE meta ADD COLUMN outdated_through INTEGER NOT NULL DEFAULT 0;
