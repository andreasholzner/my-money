-- Minveo's statements imported (US-82, ADR-0013): the cash account's
-- bookings, the depot's trades with their securities and units, and the
-- securities' prices at each month end.
--
-- The rows already there: the converted history's securities, prices,
-- legs and trades (KMyMoney's depots), legs from statements, opening
-- balances, derived legs and results (US-80); documents of every kind,
-- Minveo's statements and the depot's notices among them, filed (US-85)
-- but not imported. What each statement does to them is said with it.

-- A security known by its ISIN, as statements and notices print it. Every
-- security there is, converted from KMyMoney, holds NULL: one of them is
-- found by its symbol instead. The index holds for them, as NULLs differ.
ALTER TABLE security ADD COLUMN isin TEXT CHECK (isin IS NULL OR length(isin) = 12);
CREATE UNIQUE INDEX security_isin ON security (isin) WHERE isin IS NOT NULL;

-- The security a booking names, by the WKN its statement prints with it,
-- as Minveo's do for a buy, a sale or a distribution. Every leg there is
-- holds NULL: no importer so far read one.
ALTER TABLE leg ADD COLUMN wkn TEXT CHECK (wkn IS NULL OR wkn <> '');

-- Where a trade's units come from: KMyMoney's (`history`); for a trade
-- read from a statement, its trade notice, a lot of DAB's "Abgeschlossene
-- Geschäfte" sold that day, the units DAB's tax optimization prints with
-- its credit for the sale, the month's change in the security's units,
-- that change shared among the month's trades by their amounts, or none
-- that adds up (`unknown`, 0 units); `adjustment` is a trade with no money
-- of its own, the units of a month that does not add up, so the depot holds
-- what the statement says at its end; a distribution has `none`, no units
-- to have. Every trade there is is KMyMoney's and takes `history`, which
-- its CHECK accepts.
ALTER TABLE trade ADD COLUMN units_from TEXT NOT NULL DEFAULT 'history'
    CHECK (units_from IN ('history', 'notice', 'lot', 'tax_credit', 'change', 'shared',
                          'unknown', 'adjustment', 'none'));

-- What a statement of a depot's cash account prints of the depot at its
-- month end (ADR-0013): each security's units, in millionths, and its price
-- that day as an exact fraction in its own currency. Kept with what was read
-- of the statement, and gone with it. New: no statement is read so yet.
CREATE TABLE statement_holding (
    document_id INTEGER NOT NULL REFERENCES statement_import (document_id) ON DELETE CASCADE,
    isin        TEXT    NOT NULL CHECK (length(isin) = 12),
    wkn         TEXT    NOT NULL CHECK (wkn <> ''),
    name        TEXT    NOT NULL CHECK (name <> ''),
    units       INTEGER NOT NULL,
    currency    TEXT    NOT NULL,
    numerator   INTEGER NOT NULL,
    denominator INTEGER NOT NULL CHECK (denominator > 0),
    PRIMARY KEY (document_id, isin)
);

-- What the bank documents of a depot say of its trades, read once from the
-- archive: a trade notice's buy or sale, its units, trade day, value day
-- and amount; or a lot of "Abgeschlossene Geschäfte", its units sold and
-- the day they were sold. `depot_document_read` says which were read, by
-- which reader, those with nothing of the kind too. New: none is read yet.
CREATE TABLE depot_document_read (
    document_id INTEGER PRIMARY KEY REFERENCES document (id) ON DELETE CASCADE,
    reader      TEXT    NOT NULL
);
CREATE TABLE depot_fact (
    document_id INTEGER NOT NULL REFERENCES depot_document_read (document_id) ON DELETE CASCADE,
    kind        TEXT    NOT NULL CHECK (kind IN ('buy', 'sell', 'lot')),
    isin        TEXT    NOT NULL CHECK (length(isin) = 12),
    units       INTEGER NOT NULL CHECK (units > 0),
    trade_date  TEXT    NOT NULL,
    value_date  TEXT,
    amount      INTEGER,
    CHECK ((kind = 'lot') = (value_date IS NULL AND amount IS NULL))
);
CREATE INDEX depot_fact_isin ON depot_fact (isin);

-- A statement whose month does not add up for a security (US-82): the
-- units its trades leave unexplained, and how many of them have no units.
-- Worked out anew at each change. New.
CREATE TABLE statement_unreconciled (
    document_id INTEGER NOT NULL REFERENCES statement_import (document_id) ON DELETE CASCADE,
    isin        TEXT    NOT NULL,
    name        TEXT    NOT NULL,
    difference  INTEGER NOT NULL,
    unknown     INTEGER NOT NULL,
    PRIMARY KEY (document_id, isin)
);

-- A price read from a statement (US-82), kept anew from the statements at
-- each change; KMyMoney's are `history`, as every price there is.
ALTER TABLE price ADD COLUMN source TEXT NOT NULL DEFAULT 'history'
    CHECK (source IN ('history', 'statement'));

-- Where a leg came from (ADR-0010) may now also be `gap`: on a cash
-- account whose statements are all imported, Minveo's, the bookings of a
-- statement missing between two of them, as one, so its balance reaches
-- what the next one opens with. It has no document of its own. The column
-- is made anew, as in 0035: every leg keeps its source and document, which
-- the new check accepts as the old one did.
CREATE TEMP TABLE leg_source AS SELECT id, source, document_id FROM leg;
ALTER TABLE leg DROP COLUMN source;
UPDATE leg SET document_id = NULL;
ALTER TABLE leg ADD COLUMN source TEXT NOT NULL DEFAULT 'history'
    CHECK (source IN ('history', 'statement', 'opening', 'derived', 'result', 'gap')
           AND (source = 'statement') = (document_id IS NOT NULL));
UPDATE leg SET source = leg_source.source, document_id = leg_source.document_id
    FROM leg_source WHERE leg_source.id = leg.id;
DROP TABLE leg_source;
