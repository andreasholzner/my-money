-- Payees that are intermediaries (US-36), Vipps or PayPal: the payee of a
-- payment through one whose statement text names no party behind it. Its
-- transactions are never categorized from its history, but reviewed.
ALTER TABLE payee ADD COLUMN intermediary INTEGER NOT NULL DEFAULT 0
    CHECK (intermediary IN (0, 1));
