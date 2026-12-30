-- The trades Minveo's statements and documents (US-82) and DNB's fund
-- documents (US-94) booked become depot bookings too, as their imports
-- now keep them. Their keys are worked out by the imports, so each gets
-- one standing for it, `migrated <trade id>`, which no import gives: the
-- next change takes these out and books what the documents say anew, in
-- one transaction. Until then every trade stays as it is.
--
-- The rows of `trade`, and what each gets:
-- - KMyMoney's (`history`): nothing, as no import booked it.
-- - Those of VPS, DNB's payslips, ING DiBa and Union Investment: nothing,
--   as they are depot bookings already (0047).
-- - DNB's (`receipt`): a depot booking of `dnb_funds`.
-- - Every other one is Minveo's: a depot booking of `minveo`.
-- Of those two, a trade on a transaction with a leg the import did not
-- book itself (any leg but a `notice`, a statement's above all) was added
-- to that transaction: its depot booking names the trade. Else the
-- transaction is the import's own (a correction of Minveo's, a sale DNB's
-- documents print that nothing paid, with its `notice` leg): its depot
-- booking made it.
INSERT INTO depot_booking (importer, key, txn_id, trade_id)
SELECT CASE WHEN trade.units_from = 'receipt' THEN 'dnb_funds' ELSE 'minveo' END,
       'migrated ' || trade.id,
       trade.txn_id,
       CASE WHEN EXISTS (SELECT 1 FROM leg
                         WHERE leg.txn_id = trade.txn_id AND leg.source <> 'notice')
            THEN trade.id END
FROM trade
WHERE trade.units_from <> 'history'
  AND trade.txn_id NOT IN (SELECT txn_id FROM depot_booking);
