-- What a depot import booked from a bank's documents (a depot booking,
-- GLOSSARY.md), kept by the import that booked it under a key saying all
-- it books: a transaction it made, with its legs, its trade and its payee
-- (`trade_id` empty), or a trade it added to a transaction a statement
-- booked (`trade_id` that trade). Gone with the transaction, or with the
-- trade added.
CREATE TABLE depot_booking (
    importer TEXT    NOT NULL
        CHECK (importer IN ('minveo', 'dnb_funds', 'vps', 'ing', 'union')),
    key      TEXT    NOT NULL CHECK (key <> ''),
    txn_id   INTEGER NOT NULL REFERENCES txn (id) ON DELETE CASCADE,
    trade_id INTEGER REFERENCES trade (id) ON DELETE CASCADE,
    PRIMARY KEY (importer, key)
);
CREATE INDEX depot_booking_txn ON depot_booking (txn_id);
CREATE INDEX depot_booking_trade ON depot_booking (trade_id) WHERE trade_id IS NOT NULL;

-- The transactions VPS's documents and DNB's payslips (US-55), ING DiBa's
-- depot notices (US-93) and Union Investment's statements (US-56) booked:
-- each made its transaction. Each table's keys are unique, so they are
-- unique for their import. The keys are not those the imports now give,
-- so the next change books these anew; until then they stay as they are.
INSERT INTO depot_booking (importer, key, txn_id)
    SELECT 'vps', key, txn_id FROM share_booking;
INSERT INTO depot_booking (importer, key, txn_id)
    SELECT 'ing', key, txn_id FROM ing_depot_booking;
INSERT INTO depot_booking (importer, key, txn_id)
    SELECT 'union', key, txn_id FROM union_booking;

-- No table references these three.
DROP TABLE share_booking;
DROP TABLE ing_depot_booking;
DROP TABLE union_booking;
