-- Where a trade's units come from says only how they are known: printed,
-- one of the ways a month of Minveo's works them out (US-82), or none, of
-- a distribution. Who booked the trade is the depot bookings' to say
-- (0047, 0048); a trade none booked is KMyMoney's.
--
-- Made anew, as in 0039, since the CHECK changes: the column is in no
-- index. Every row of `trade` keeps its value, but for three:
-- - `history` (KMyMoney's), `receipt` (DNB's fund documents, its rounding
--   included) and `notice` (a notice, VPS's, ING DiBa's, Union
--   Investment's statements, Minveo's notices) are all printed: `printed`.
-- - `lot`, `tax_credit`, `change`, `shared`, `unknown`, `adjustment` and
--   `none` stay as they are.
-- The new column's default, `printed`, passes the new CHECK for every row
-- before the UPDATE gives each its own.
CREATE TEMP TABLE trade_units_from AS
    SELECT id,
           CASE WHEN units_from IN ('history', 'receipt', 'notice') THEN 'printed'
                ELSE units_from END AS units_from
    FROM trade;
ALTER TABLE trade DROP COLUMN units_from;
ALTER TABLE trade ADD COLUMN units_from TEXT NOT NULL DEFAULT 'printed'
    CHECK (units_from IN ('printed', 'lot', 'tax_credit', 'change', 'shared',
                          'unknown', 'adjustment', 'none'));
UPDATE trade SET units_from = trade_units_from.units_from
    FROM trade_units_from WHERE trade_units_from.id = trade.id;
DROP TABLE trade_units_from;
