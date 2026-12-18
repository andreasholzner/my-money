-- The ledger's content: accounts, categories, securities and transactions
-- (US-13 to US-15). Filled for now only by the conversion from KMyMoney,
-- which replaces all of it on every run. Amounts are whole minor units
-- (cents, øre) of their currency; units of a security are millionths.

-- The owner's accounts. A depot holds securities (its trades); the money of a
-- depot is in an account of its own.
CREATE TABLE account (
    id       INTEGER PRIMARY KEY,
    name     TEXT    NOT NULL UNIQUE CHECK (name <> ''),
    currency TEXT    NOT NULL,
    bank     TEXT,
    closed   INTEGER NOT NULL CHECK (closed IN (0, 1)),
    depot    INTEGER NOT NULL CHECK (depot IN (0, 1))
);

-- One set of categories for all currencies, each with a German and a
-- Norwegian name (US-14), nested one level: a category with a parent has no
-- children.
CREATE TABLE category (
    id        INTEGER PRIMARY KEY,
    parent_id INTEGER REFERENCES category (id),
    name_de   TEXT    NOT NULL CHECK (name_de <> ''),
    name_no   TEXT    NOT NULL CHECK (name_no <> '')
);
CREATE UNIQUE INDEX category_name_de ON category (ifnull(parent_id, 0), name_de);
CREATE UNIQUE INDEX category_name_no ON category (ifnull(parent_id, 0), name_no);
CREATE TRIGGER category_nests_one_level
BEFORE INSERT ON category
WHEN NEW.parent_id IS NOT NULL
 AND (SELECT parent_id FROM category WHERE id = NEW.parent_id) IS NOT NULL
BEGIN
    SELECT RAISE(ABORT, 'categories nest one level');
END;
CREATE TRIGGER category_stays_one_level
BEFORE UPDATE OF parent_id ON category
WHEN NEW.parent_id IS NOT NULL
 AND ((SELECT parent_id FROM category WHERE id = NEW.parent_id) IS NOT NULL
      OR EXISTS (SELECT 1 FROM category WHERE parent_id = NEW.id))
BEGIN
    SELECT RAISE(ABORT, 'categories nest one level');
END;

CREATE TABLE security (
    id       INTEGER PRIMARY KEY,
    name     TEXT NOT NULL UNIQUE CHECK (name <> ''),
    symbol   TEXT,
    currency TEXT NOT NULL
);

-- The price of one unit of a security on a date, exactly as a fraction.
CREATE TABLE price (
    security_id INTEGER NOT NULL REFERENCES security (id),
    date        TEXT    NOT NULL,
    currency    TEXT    NOT NULL,
    numerator   INTEGER NOT NULL,
    denominator INTEGER NOT NULL CHECK (denominator > 0),
    PRIMARY KEY (security_id, date, currency)
);

CREATE TABLE payee (
    id   INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE CHECK (name <> '')
);

-- A transaction (named `txn`, as TRANSACTION is a word of SQL): one
-- movement of money on a date. Its legs are on the owner's accounts (two or
-- more make a transfer, possibly between currencies), its splits assign it
-- to categories, its trades move a security in a depot.
CREATE TABLE txn (
    id       INTEGER PRIMARY KEY,
    date     TEXT    NOT NULL,
    payee_id INTEGER REFERENCES payee (id)
);

-- What the transaction does to one account, in the account's currency, with
-- the statement text as the statement prints it.
CREATE TABLE leg (
    id             INTEGER PRIMARY KEY,
    txn_id         INTEGER NOT NULL REFERENCES txn (id),
    account_id     INTEGER NOT NULL REFERENCES account (id),
    amount         INTEGER NOT NULL,
    statement_text TEXT
);
CREATE INDEX leg_account ON leg (account_id);
CREATE INDEX leg_txn ON leg (txn_id);

-- A part of the transaction in one category, negative for spending, in the
-- currency the transaction was made in.
CREATE TABLE split (
    id          INTEGER PRIMARY KEY,
    txn_id      INTEGER NOT NULL REFERENCES txn (id),
    category_id INTEGER NOT NULL REFERENCES category (id),
    amount      INTEGER NOT NULL,
    currency    TEXT    NOT NULL
);
CREATE INDEX split_txn ON split (txn_id);
CREATE INDEX split_category ON split (category_id);

-- A security bought, sold, added, removed or paying a dividend in a depot:
-- its units, and the amount in the transaction's currency.
CREATE TABLE trade (
    id          INTEGER PRIMARY KEY,
    txn_id      INTEGER NOT NULL REFERENCES txn (id),
    depot_id    INTEGER NOT NULL REFERENCES account (id),
    security_id INTEGER NOT NULL REFERENCES security (id),
    kind        TEXT    NOT NULL CHECK (kind IN ('buy', 'sell', 'add', 'remove', 'dividend')),
    units       INTEGER NOT NULL,
    amount      INTEGER NOT NULL,
    currency    TEXT    NOT NULL
);
CREATE INDEX trade_txn ON trade (txn_id);
