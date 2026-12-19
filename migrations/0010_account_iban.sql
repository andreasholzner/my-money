-- The account's IBAN beside its number, both as KMyMoney has them (US-18):
-- the account's page shows both, and a statement is filed under the account
-- either of them matches. Filled by the next conversion.
ALTER TABLE account ADD COLUMN iban TEXT;
