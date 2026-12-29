-- Prices entered by hand (US-60): the owner's price of one unit of a
-- security on a day, in the security's currency, as a last resort. Apart
-- from `price` and `fetched_price`, which win over these for the same day:
-- the documents' prices are worked out anew at each change, and a
-- conversion from KMyMoney replaces the securities with all that hangs on
-- them, these too. A new table: no row is there yet.
CREATE TABLE entered_price (
    security_id INTEGER NOT NULL REFERENCES security (id) ON DELETE CASCADE,
    date        TEXT    NOT NULL,
    numerator   INTEGER NOT NULL CHECK (numerator > 0),
    denominator INTEGER NOT NULL CHECK (denominator > 0),
    PRIMARY KEY (security_id, date)
);
