-- Exchange rates (US-45): Norges Bank's reference rate of a currency against
-- NOK that applies on a day, fetched when needed and kept for good. A day
-- without a rate of its own (weekend, holiday) has that of `banking_day`,
-- the last banking day before it. Kept only for days that are over, so a
-- rate not yet published that day is fetched again.
CREATE TABLE exchange_rate (
    currency     TEXT NOT NULL,
    day          TEXT NOT NULL,
    -- NOK for one unit of the currency, as a decimal: '12.0205'.
    nok_per_unit TEXT NOT NULL,
    banking_day  TEXT NOT NULL,
    PRIMARY KEY (currency, day)
);
