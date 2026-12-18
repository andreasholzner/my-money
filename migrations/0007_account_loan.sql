-- A loan (US-70): money the owner owes, such as the house loan. Its balance
-- is negative, what is still owed, and the overview shows it apart from the
-- banks' accounts.
ALTER TABLE account ADD COLUMN loan INTEGER NOT NULL DEFAULT 0 CHECK (loan IN (0, 1));
