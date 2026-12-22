-- Whether the source held the record when it was last read: one that is gone
-- since may have changed its number.
ALTER TABLE hidden ADD COLUMN met INTEGER NOT NULL DEFAULT 1;
