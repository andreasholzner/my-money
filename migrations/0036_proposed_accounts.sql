-- Accounts proposed from a statement (US-92, ADR-0013).
--
-- A depot's cash account: the account its money is in. Every account there
-- is, converted from KMyMoney or made from a statement, holds NULL, none:
-- the owner links a depot to its cash account on the cash account's page,
-- or the proposal of a statement naming both does. Dropping the cash
-- account unlinks its depot.
ALTER TABLE account ADD COLUMN cash_account_id INTEGER
    REFERENCES account (id) ON DELETE SET NULL;

-- The depot a recognized statement names beside its account, as printed:
-- such a statement waits in the list to file until the ledger has the
-- depot too. Every document there is holds NULL: no recognizer so far
-- reads a depot from a statement, so none names one.
ALTER TABLE document ADD COLUMN depot_number TEXT;
