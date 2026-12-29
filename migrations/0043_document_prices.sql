-- Prices from documents (US-58): a price a bank document prints is kept
-- with the document it came from, a price from the history (KMyMoney's)
-- with none. The documents' prices are worked out anew at each change,
-- the history's kept over theirs and, of two documents printing one for
-- the same day, that of the document filed first.
--
-- The rows already there: KMyMoney's prices (`source` 'history'), and
-- those read from Minveo's statements ('statement') and from DNB's, VPS's
-- and Union Investment's documents ('receipt'). Those of documents are
-- deleted, as their document is not recorded with them: the next change
-- keeps them again, with it. KMyMoney's stay as they are, and get no
-- document. The column `source` is in no index; the primary key stays.
DELETE FROM price WHERE source <> 'history';
ALTER TABLE price DROP COLUMN source;
-- NULL on every row left, KMyMoney's.
ALTER TABLE price ADD COLUMN document_id INTEGER REFERENCES document (id) ON DELETE CASCADE;
CREATE INDEX price_document ON price (document_id);

-- A trade notice's price, as ING DiBa's (`ing_depot_fact`, a buy or sell)
-- and Minveo's (`depot_fact`, a buy or sell) print it, and the price a
-- depot statement of ING DiBa's prints with the units held: as an exact
-- fraction, in the currency printed (ING's in the fact's `currency`). NULL
-- on every row already there; the readers `ing-depot-2` and `dab-2` read
-- every document anew at the next change, which replaces those rows.
ALTER TABLE ing_depot_fact ADD COLUMN numerator INTEGER;
ALTER TABLE ing_depot_fact ADD COLUMN denominator INTEGER
    CHECK (denominator IS NULL OR denominator > 0);
ALTER TABLE depot_fact ADD COLUMN numerator INTEGER;
ALTER TABLE depot_fact ADD COLUMN denominator INTEGER
    CHECK (denominator IS NULL OR denominator > 0);
ALTER TABLE depot_fact ADD COLUMN currency TEXT
    CHECK (currency IS NULL OR length(currency) = 3);

-- A fact of a DNB document of the kind `price` may now be one without an
-- ISIN, as the holdings of DNB's receipts and monthly statements print a
-- fund's price without one. The CHECK is the table's, which no ALTER can
-- change, so the table is made anew rather than changed in place, as
-- 0040 made it: no table references it, so dropping the old
-- one deletes nothing else. Every row there is copied, and the new CHECK,
-- which differs only there, accepts each as the old one did. They are
-- read anew by the reader `dnb-fund-3` at the next change, which replaces
-- them.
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
        WHEN 'price' THEN fund IS NOT NULL AND day IS NOT NULL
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
