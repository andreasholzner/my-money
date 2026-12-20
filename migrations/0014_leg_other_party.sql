-- What N26's statements print of a transaction besides (US-25): the other
-- party's name, the kind of transaction as the bank names it, and the
-- bank's own category of a card payment, each as printed.
ALTER TABLE leg ADD COLUMN other_party TEXT;
ALTER TABLE leg ADD COLUMN kind TEXT;
ALTER TABLE leg ADD COLUMN bank_category TEXT;
