-- As migrations/0025_freeze_flags.sql, which says why.

CREATE TABLE frozen_flags (
    project   TEXT COLLATE "C" NOT NULL,
    flag      TEXT COLLATE "C" NOT NULL,
    number    BIGINT NOT NULL,
    frozen_by TEXT COLLATE "C" NOT NULL,
    frozen_at BIGINT NOT NULL,
    PRIMARY KEY (project, flag),
    FOREIGN KEY (project, flag) REFERENCES flags (project, name) ON DELETE CASCADE
);

CREATE TABLE frozen_devices (
    project   TEXT COLLATE "C" NOT NULL,
    flag      TEXT COLLATE "C" NOT NULL,
    number    BIGINT NOT NULL,
    device_id TEXT COLLATE "C" NOT NULL,
    PRIMARY KEY (project, flag, number, device_id),
    FOREIGN KEY (project, flag) REFERENCES flags (project, name) ON DELETE CASCADE,
    FOREIGN KEY (project, device_id) REFERENCES devices (project, id) ON DELETE CASCADE
);
CREATE INDEX frozen_devices_device ON frozen_devices (project, device_id);

CREATE TABLE loose_freezes (
    number  BIGINT PRIMARY KEY,
    project TEXT COLLATE "C" NOT NULL,
    flag    TEXT COLLATE "C" NOT NULL,
    ended   BIGINT NOT NULL CHECK (ended IN (0, 1))
);

CREATE TABLE loose_devices (
    number    BIGINT NOT NULL REFERENCES loose_freezes (number) ON DELETE CASCADE,
    project   TEXT COLLATE "C" NOT NULL,
    device_id TEXT COLLATE "C" NOT NULL,
    PRIMARY KEY (number, device_id),
    FOREIGN KEY (project, device_id) REFERENCES devices (project, id) ON DELETE CASCADE
);
CREATE INDEX loose_devices_device ON loose_devices (project, device_id);

CREATE INDEX device_sets_number ON device_sets (project, number);

ALTER TABLE meta ADD COLUMN outdated_through BIGINT NOT NULL DEFAULT 0;
