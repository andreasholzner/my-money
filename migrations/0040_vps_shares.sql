-- VPS's documents of the aksjesparekonto imported (US-55): the employee
-- share program's lots, shares bought and dividends on the ASK's cash
-- account and depot, from 2025 on; and the shares VPS says are held,
-- checked against the depot.
--
-- The rows already there: the converted history's legs, trades,
-- securities and prices, Bouvet's lots and dividends up to 2024 among
-- them; legs from statements and those of the ASK's fund sales read from
-- DNB's receipts (`notice`); DNB's fund documents read by `dnb-fund-1`,
-- with their facts in `fund_fact`; Minveo's depot documents read. What
-- each statement does to them is said with it.

-- A fact of a DNB document may now also be a lot moved into the VPS
-- account, shares bought, a dividend (`lot`, `share_buy`, `dividend`),
-- each with its company, ISIN, day, shares and amount, and a security's
-- price on a day (`price`). The kinds are in the table's CHECK, so the
-- table is made anew: no table references it, so dropping the old one
-- deletes nothing else. Every row there is, of the kinds of US-94, is
-- copied, and the new CHECK accepts it as the old one did. They are read
-- anew by the reader `dnb-fund-2` at the next change, which replaces them.
CREATE TABLE fund_fact_new (
    document_id INTEGER NOT NULL REFERENCES depot_document_read (document_id) ON DELETE CASCADE,
    kind        TEXT    NOT NULL CHECK (kind IN ('buy', 'sell', 'fee', 'held', 'cash',
                                                 'cash_account', 'lot', 'share_buy',
                                                 'dividend', 'price')),
    fund        TEXT    CHECK (fund IS NULL OR fund <> ''),
    isin        TEXT    CHECK (isin IS NULL OR length(isin) = 12),
    day         TEXT,
    units       INTEGER CHECK (units IS NULL OR units >= 0),
    numerator   INTEGER,
    denominator INTEGER CHECK (denominator IS NULL OR denominator > 0),
    amount      INTEGER,
    account     TEXT    CHECK (account IS NULL OR account <> ''),
    CHECK (CASE kind
        WHEN 'cash_account' THEN account IS NOT NULL AND day IS NULL
        WHEN 'cash' THEN day IS NOT NULL AND amount IS NOT NULL AND fund IS NULL
        WHEN 'held' THEN fund IS NOT NULL AND day IS NOT NULL AND units IS NOT NULL
        WHEN 'price' THEN fund IS NOT NULL AND isin IS NOT NULL AND day IS NOT NULL
                          AND numerator IS NOT NULL AND denominator IS NOT NULL
        WHEN 'lot' THEN fund IS NOT NULL AND isin IS NOT NULL AND day IS NOT NULL
                        AND units IS NOT NULL AND amount IS NOT NULL
        WHEN 'share_buy' THEN fund IS NOT NULL AND isin IS NOT NULL AND day IS NOT NULL
                              AND units IS NOT NULL AND amount IS NOT NULL
        WHEN 'dividend' THEN fund IS NOT NULL AND isin IS NOT NULL AND day IS NOT NULL
                             AND units IS NOT NULL AND amount IS NOT NULL
        ELSE fund IS NOT NULL AND day IS NOT NULL AND units IS NOT NULL
             AND amount IS NOT NULL AND denominator IS NOT NULL
    END)
);
INSERT INTO fund_fact_new (rowid, document_id, kind, fund, isin, day, units, numerator,
                           denominator, amount, account)
    SELECT rowid, document_id, kind, fund, isin, day, units, numerator, denominator, amount,
           account
    FROM fund_fact;
DROP TABLE fund_fact;
ALTER TABLE fund_fact_new RENAME TO fund_fact;
CREATE INDEX fund_fact_document ON fund_fact (document_id);

-- The transactions booked from VPS's documents and DNB's payslips (US-55),
-- each by what it books: a lot's salary or buy, a buy, a dividend, with
-- its security, day, shares, amount and cash account. They stay while
-- their documents say the same, so what the owner set on them, a payee
-- or a category, stays too. Gone with the transaction. New: none is
-- booked yet.
CREATE TABLE share_booking (
    txn_id INTEGER PRIMARY KEY REFERENCES txn (id) ON DELETE CASCADE,
    key    TEXT    NOT NULL UNIQUE CHECK (key <> '')
);
