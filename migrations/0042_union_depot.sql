-- Union Investment's yearly statements imported (US-56): the bookings of
-- each Abrechnung from 2025 on, a depot fee's sale and an allowance's buy,
-- on the UnionDepot and a cash account of its own; and the units each
-- statement says the depot holds, checked against it.
--
-- Two new tables, both empty; no row already in the ledger is changed.
-- The statements are filed already, under the depot, read by no reader
-- yet. The history's security of the fund gets its ISIN, and the depot its
-- cash account, from the import at the next change, not here.

-- What Union Investment's yearly statements say, read once from the
-- archive, as `depot_document_read` says (with the reader
-- `union-depot-1`): a booking (`fee`, `allowance`, `payment`) with its
-- fund, day, units, amount and the fee paid; the units of a fund held on a
-- day; a fund's price on a day; the day an Abrechnung ends.
CREATE TABLE union_fact (
    document_id INTEGER NOT NULL REFERENCES depot_document_read (document_id) ON DELETE CASCADE,
    kind        TEXT    NOT NULL CHECK (kind IN ('fee', 'allowance', 'payment', 'held', 'price',
                                                 'settled')),
    fund        TEXT    CHECK (fund IS NULL OR fund <> ''),
    isin        TEXT    CHECK (isin IS NULL OR length(isin) = 12),
    day         TEXT    NOT NULL,
    units       INTEGER CHECK (units IS NULL OR units >= 0),
    amount      INTEGER CHECK (amount IS NULL OR amount >= 0),
    fee         INTEGER CHECK (fee IS NULL OR fee >= 0),
    numerator   INTEGER,
    denominator INTEGER CHECK (denominator IS NULL OR denominator > 0),
    CHECK (CASE kind
        WHEN 'settled' THEN fund IS NULL
        WHEN 'held' THEN fund IS NOT NULL AND units IS NOT NULL
        WHEN 'price' THEN fund IS NOT NULL AND numerator IS NOT NULL
                          AND denominator IS NOT NULL
        ELSE fund IS NOT NULL AND units IS NOT NULL AND amount IS NOT NULL
             AND fee IS NOT NULL
    END)
);
CREATE INDEX union_fact_document ON union_fact (document_id);

-- The transactions booked from Union Investment's statements, each by what
-- it books: a sale or buy of units, a fee, an allowance, with its depot,
-- security, day, units, amount and cash account. They stay while their
-- statements say the same, so what the owner set on them, a category above
-- all, stays too. Gone with the transaction.
CREATE TABLE union_booking (
    txn_id INTEGER PRIMARY KEY REFERENCES txn (id) ON DELETE CASCADE,
    key    TEXT    NOT NULL UNIQUE CHECK (key <> '')
);
