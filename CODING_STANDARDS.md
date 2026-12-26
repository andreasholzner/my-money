# Coding standards

## Migrations work on the real ledger

A migration runs once, on the deployed ledger, and that ledger is full: the history converted from
KMyMoney, legs read from statements, matched and proposed transfers, filed documents. Write every
migration for that ledger. The tests start from an empty one, so a migration that passes them has
still never met a row.

For each statement that touches an existing table, name the rows already in it and say what the
statement does to each kind:

- **`ADD COLUMN`** tests the new column's CHECK and NOT NULL against every existing row, holding
  the DEFAULT, before anything after it runs. A default that a following `UPDATE` corrects fails on
  the first row it is wrong for. Then hold the check off for the `ALTER` and the backfill, and test
  every row afterwards, as `migrations/0031_leg_source.sql` does:

  ```sql
  PRAGMA ignore_check_constraints = ON;
  ALTER TABLE … ADD COLUMN col … CHECK (…);
  UPDATE …;                                   -- the backfill
  PRAGMA ignore_check_constraints = OFF;
  UPDATE … SET col = col;                     -- every row tested against the CHECK
  ```

- **A backfill** gives every existing row a value its constraints accept, including the kinds the
  tests rarely make: legs from statements, legs with a `transfer_to`, transactions of more than two
  legs, KMyMoney's history.
- **A new UNIQUE index or constraint** holds for the rows already there.
- **A table rebuilt** (created anew, copied, dropped, renamed) runs with foreign keys on, so
  dropping the old table deletes the rows that reference it with `ON DELETE CASCADE`: dropping `leg`
  empties `transfer_proposal`. Change a table in place with `ADD COLUMN` and `DROP COLUMN`.

`scripts/deploy.sh` rehearses every new migration on a copy of the deployed ledger and refuses the
deploy if it fails ([docs/deployment.md](docs/deployment.md#deploying-a-change)).

## Clippy stays clean

CI on GitHub runs clippy with warnings as errors, on the host and on wasm, and fails on any
warning. Before committing, run both and fix what they report, including warnings in code the
change did not touch (a newer toolchain may add lints):

```sh
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo clippy -p my-money-types -p my-money-ui --target wasm32-unknown-unknown --locked -- -D warnings
```

Silence a lint only where the code means what it says, with `#[allow(…)]` on the smallest item
and a comment saying why, as the tests do for amounts written as units and hundredths
(`1_234_50`).
