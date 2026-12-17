-- The ledger itself: one row, saying when it was created. Shown on the start
-- page, so a redeploy that kept the volume shows the same moment (US-1).
CREATE TABLE ledger (
    id         INTEGER PRIMARY KEY CHECK (id = 1),
    created_at TEXT NOT NULL
);
