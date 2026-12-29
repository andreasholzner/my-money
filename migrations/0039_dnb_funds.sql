-- DNB's fund documents imported (US-94): the trades of the aksjesparekonto's
-- funds in 2025, from its monthly fund statements and receipts, on the
-- ASK's depot; a sale's money on the ASK's cash account, read from its
-- receipt, as that account has no statements; and what the documents say
-- the depot holds and the cash account has, checked against the ledger.
--
-- The rows already there: the converted history's legs, trades and
-- securities and prices, the ASK's depot and its funds among them;
-- Minveo's month-end prices read from its statements; legs from
-- statements, 1260.45.16860's savings plan debits of 2025 among them;
-- opening balances, derived legs and results (US-80), the legs making up a
-- missing statement (US-82); Minveo's trades with their units' sources;
-- documents of every kind, DNB's fund documents among them, filed under
-- the bank or under 1260.45.16860, and Minveo's depot documents read
-- (`depot_document_read`). What each statement does to them is said with it.

-- Where a leg came from (ADR-0010) may now also be `notice`: read from a
-- bank document that is no statement, the money of a sale on the ASK's
-- cash account, read from its receipt, as the account has no statements.
-- It has no document of its own as a statement's leg has. The column is
-- made anew, as in 0038: every leg keeps its source and document, which
-- the new check accepts as the old one did.
CREATE TEMP TABLE leg_source AS SELECT id, source, document_id FROM leg;
ALTER TABLE leg DROP COLUMN source;
UPDATE leg SET document_id = NULL;
ALTER TABLE leg ADD COLUMN source TEXT NOT NULL DEFAULT 'history'
    CHECK (source IN ('history', 'statement', 'opening', 'derived', 'result', 'gap', 'notice')
           AND (source = 'statement') = (document_id IS NOT NULL));
UPDATE leg SET source = leg_source.source, document_id = leg_source.document_id
    FROM leg_source WHERE leg_source.id = leg.id;
DROP TABLE leg_source;

-- Where a trade's units come from may now also be `receipt`: DNB's
-- monthly fund statement or receipt printing the trade with its units.
-- Made anew as the leg's source: every trade, KMyMoney's and Minveo's,
-- keeps its source, which the new check accepts as the old one did.
CREATE TEMP TABLE trade_units_from AS SELECT id, units_from FROM trade;
ALTER TABLE trade DROP COLUMN units_from;
ALTER TABLE trade ADD COLUMN units_from TEXT NOT NULL DEFAULT 'history'
    CHECK (units_from IN ('history', 'notice', 'lot', 'tax_credit', 'change', 'shared',
                          'unknown', 'adjustment', 'none', 'receipt'));
UPDATE trade SET units_from = trade_units_from.units_from
    FROM trade_units_from WHERE trade_units_from.id = trade.id;
DROP TABLE trade_units_from;

-- A price may now also be read from DNB's fund documents (`receipt`), kept
-- anew from them at each change, apart from those read from Minveo's
-- statements (`statement`). Made anew as the leg's source: every price,
-- KMyMoney's and those of Minveo's statements, keeps its source, which the
-- new check accepts as the old one did. The column is in no index, and the
-- primary key stays as it is.
CREATE TEMP TABLE price_source AS SELECT security_id, date, currency, source FROM price;
ALTER TABLE price DROP COLUMN source;
ALTER TABLE price ADD COLUMN source TEXT NOT NULL DEFAULT 'history'
    CHECK (source IN ('history', 'statement', 'receipt'));
UPDATE price SET source = price_source.source
    FROM price_source
    WHERE price_source.security_id = price.security_id AND price_source.date = price.date
      AND price_source.currency = price.currency;
DROP TABLE price_source;

-- What DNB's documents of the aksjesparekonto say of it, read once from
-- the archive, as `depot_document_read` says (with the reader `dnb-fund-1`):
-- a fund's trade, with its day, units, price, amount and the account that
-- paid for it if printed; the units of a fund held on a day; the ASK's
-- cash on a day; the number of the account its money is in. New: none is
-- read yet.
CREATE TABLE fund_fact (
    document_id INTEGER NOT NULL REFERENCES depot_document_read (document_id) ON DELETE CASCADE,
    kind        TEXT    NOT NULL CHECK (kind IN ('buy', 'sell', 'fee', 'held', 'cash',
                                                 'cash_account')),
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
        ELSE fund IS NOT NULL AND day IS NOT NULL AND units IS NOT NULL
             AND amount IS NOT NULL AND denominator IS NOT NULL
    END)
);
CREATE INDEX fund_fact_document ON fund_fact (document_id);

-- A fund's units on a day that a document of the ASK states and its depot
-- does not hold (US-94): what the document says and what the depot holds.
-- Worked out anew at each change. New.
CREATE TABLE depot_mismatch (
    document_id INTEGER NOT NULL REFERENCES document (id) ON DELETE CASCADE,
    depot_id    INTEGER NOT NULL REFERENCES account (id) ON DELETE CASCADE,
    security    TEXT    NOT NULL CHECK (security <> ''),
    day         TEXT    NOT NULL,
    printed     INTEGER NOT NULL,
    held        INTEGER NOT NULL,
    PRIMARY KEY (document_id, security, day)
);
