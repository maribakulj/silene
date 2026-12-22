-- A source nobody could read for too long is closed: its records leave every
-- table, and only this stays, of those the public had seen. When it opens again,
-- what is missing then is told as deleted. Nothing public reads this table.
ALTER TABLE sources ADD COLUMN closed INTEGER;
CREATE TABLE away (
    source TEXT NOT NULL,
    id TEXT NOT NULL,
    -- JSON array of collection slugs.
    collections TEXT NOT NULL,
    PRIMARY KEY (source, id)
) WITHOUT ROWID;
