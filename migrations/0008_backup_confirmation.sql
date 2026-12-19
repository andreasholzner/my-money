-- The last backup the backup binary confirmed complete (US-12): one row,
-- replaced at each confirmation. Its moment decides whether the things to do
-- remind of the backup.
CREATE TABLE backup_confirmation (
    id           INTEGER PRIMARY KEY CHECK (id = 1),
    confirmed_at TEXT NOT NULL
);
