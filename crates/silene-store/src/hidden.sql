-- The records a person hid one by one: no reading brings them back. Nothing
-- public reads this table.
CREATE TABLE hidden (
    -- The public identifier.
    id TEXT PRIMARY KEY,
    source TEXT NOT NULL,
    -- The source's own.
    record TEXT NOT NULL,
    since INTEGER NOT NULL,
    reason TEXT
) WITHOUT ROWID;
