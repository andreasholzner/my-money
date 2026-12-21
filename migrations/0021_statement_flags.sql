-- Why a statement most likely does not add up (US-34), worked out when it
-- is read: 'wrong_sign' or 'read_twice', with that transaction's booking
-- date, statement text and amount; 'not_read' for neither. NULL while it
-- adds up, and for one read before the reason was worked out, which is
-- read again to work it out.
ALTER TABLE statement_import ADD COLUMN misread TEXT
    CHECK (misread IN ('wrong_sign', 'read_twice', 'not_read'));
ALTER TABLE statement_import ADD COLUMN misread_date TEXT;
ALTER TABLE statement_import ADD COLUMN misread_text TEXT;
ALTER TABLE statement_import ADD COLUMN misread_amount INTEGER;

-- A failed check of a statement the owner accepted with a reason of their
-- own (US-34): an interpretation, taken back by deleting it. It holds for
-- the difference it was accepted at only: a statement failing by another
-- is flagged again. 'continuity' is US-32's check, 'kmymoney' US-33's; a
-- statement that does not add up cannot be accepted.
CREATE TABLE statement_check_accepted (
    document_id INTEGER NOT NULL REFERENCES document (id) ON DELETE CASCADE,
    check_kind TEXT NOT NULL CHECK (check_kind IN ('continuity', 'kmymoney')),
    difference INTEGER NOT NULL,
    reason TEXT NOT NULL CHECK (reason <> ''),
    PRIMARY KEY (document_id, check_kind)
);
