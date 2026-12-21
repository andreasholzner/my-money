-- Names a payee had before the owner renamed it, or that payees merged into
-- it had (US-37), by their key: a payee derived anew of such a name, from
-- the statement text or as KMyMoney's pairs teach it (US-35), is this one.
-- A payee with a former name stays in the ledger without transactions.
CREATE TABLE payee_former_name (
    key      TEXT    PRIMARY KEY,
    payee_id INTEGER NOT NULL REFERENCES payee (id)
);
