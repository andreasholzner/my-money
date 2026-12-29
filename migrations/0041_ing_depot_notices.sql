-- ING DiBa's depot notices imported (US-93): the trades and income of the
-- Direkt-Depot from 2025 on, from its trade notices and income notices, on
-- the depot and the account their money was settled on, Diba Extra; and the
-- units its depot statements say it holds, checked against it.
--
-- Two new tables, both empty; no row already in the ledger is changed. The
-- documents of the depot are filed already, read by no reader yet; DNB's
-- and Minveo's are read by theirs and stay so.

-- What ING DiBa's documents of a depot say, read once from the archive, as
-- `depot_document_read` says (with the reader `ing-depot-1`): a buy or sale
-- with its order, security, units, day of execution, "Endbetrag" and IBAN;
-- income with its security, day of payment, money and IBAN; the order a
-- cancellation takes back; the units of a security held on a day.
CREATE TABLE ing_depot_fact (
    document_id  INTEGER NOT NULL REFERENCES depot_document_read (document_id) ON DELETE CASCADE,
    kind         TEXT    NOT NULL CHECK (kind IN ('buy', 'sell', 'income', 'cancelled', 'held')),
    order_number TEXT    CHECK (order_number IS NULL OR order_number <> ''),
    isin         TEXT    CHECK (isin IS NULL OR length(isin) = 12),
    name         TEXT    CHECK (name IS NULL OR name <> ''),
    currency     TEXT    CHECK (currency IS NULL OR length(currency) = 3),
    day          TEXT,
    units        INTEGER CHECK (units IS NULL OR units >= 0),
    amount       INTEGER,
    iban         TEXT,
    CHECK (CASE kind
        WHEN 'cancelled' THEN order_number IS NOT NULL AND isin IS NULL
        WHEN 'held' THEN isin IS NOT NULL AND name IS NOT NULL AND day IS NOT NULL
                         AND units IS NOT NULL
        WHEN 'income' THEN isin IS NOT NULL AND name IS NOT NULL AND day IS NOT NULL
                           AND amount IS NOT NULL AND iban IS NOT NULL
        ELSE order_number IS NOT NULL AND isin IS NOT NULL AND name IS NOT NULL
             AND day IS NOT NULL AND units IS NOT NULL AND amount IS NOT NULL
             AND iban IS NOT NULL
    END)
);
CREATE INDEX ing_depot_fact_document ON ing_depot_fact (document_id);

-- The transactions booked from ING DiBa's notices, each by what it books:
-- a trade, or income, with its depot, security, day, units, amount and
-- cash account. They stay while their notices say the same, so what the
-- owner set on them, a category above all, stays too. Gone with the
-- transaction.
CREATE TABLE ing_depot_booking (
    txn_id INTEGER PRIMARY KEY REFERENCES txn (id) ON DELETE CASCADE,
    key    TEXT    NOT NULL UNIQUE CHECK (key <> '')
);
