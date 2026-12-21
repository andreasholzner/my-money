-- Reference rates matching transfers between currencies needed and could
-- not fetch (US-46), as Norges Bank could not be reached: each of a currency
-- on a day. Replaced whole each time transfers are matched; while any is
-- here, the things to do say so.
CREATE TABLE exchange_rate_missing (
    currency TEXT NOT NULL,
    day      TEXT NOT NULL,
    PRIMARY KEY (currency, day)
);
