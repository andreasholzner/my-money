-- Prices on demand (US-59): a security's daily prices fetched from Yahoo
-- Finance when a view needs them, and kept.
--
-- The symbol Yahoo Finance knows a security by, found by its ISIN. The rows
-- already there, the history's securities and those the depots' imports
-- added, hold NULL: none has been looked for yet. No CHECK tests a row
-- holding NULL, no index is added.
ALTER TABLE security ADD COLUMN yahoo_symbol TEXT
    CHECK (yahoo_symbol IS NULL OR yahoo_symbol <> '');

-- The price of one unit at the close of a trading day, as Yahoo Finance
-- gives it: an exact fraction, in its currency. Apart from `price`, whose
-- prices, the history's and the documents', win over these for the same
-- day: those of the documents are worked out anew at each change, these
-- stay. A new table: no row is there yet.
CREATE TABLE fetched_price (
    security_id INTEGER NOT NULL REFERENCES security (id) ON DELETE CASCADE,
    date        TEXT    NOT NULL,
    currency    TEXT    NOT NULL CHECK (length(currency) = 3),
    numerator   INTEGER NOT NULL CHECK (numerator > 0),
    denominator INTEGER NOT NULL CHECK (denominator > 0),
    PRIMARY KEY (security_id, date)
);

-- What was fetched of a security: the days asked for and answered, which
-- are not asked for again (from `fetched_from` through `fetched_through`,
-- each settled when asked: a week over, as fund prices come late), and why
-- the last look could not fetch what it needed, if it could not. A new table: no row is there yet.
CREATE TABLE price_fetch (
    security_id     INTEGER PRIMARY KEY REFERENCES security (id) ON DELETE CASCADE,
    fetched_from    TEXT,
    fetched_through TEXT,
    problem         TEXT CHECK (problem IN ('no-isin', 'not-found', 'failed')),
    CHECK ((fetched_from IS NULL) = (fetched_through IS NULL)),
    CHECK (fetched_from IS NULL OR fetched_from <= fetched_through)
);
