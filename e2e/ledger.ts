// The ledger the tests look at: made-up accounts shaped like the owner's,
// written straight into the ledger the server made, as the conversion from
// KMyMoney would have filled it (US-13).
import { DatabaseSync } from "node:sqlite";
import { ACCOUNTS, DAILY_PURCHASES } from "./fixture";
import { FUND_ISIN, SOLD_FUND_ISIN } from "./yahoo-finance";

export function fill(dbPath: string) {
  const db = new DatabaseSync(dbPath);
  db.exec("PRAGMA busy_timeout = 5000");
  db.exec(`
    INSERT INTO account (id, name, currency, bank, closed, depot, loan, number, iban) VALUES
      (1, 'DNB brukskonto', 'NOK', 'DNB', 0, 0, 0, '1234.56.78903', 'NO1212345678903'),
      (2, 'DNB sparekonto', 'NOK', 'DNB', 0, 0, 0, NULL, NULL),
      (3, 'N26 Konto', 'EUR', 'N26', 0, 0, 0, NULL, 'DE11100110012600000001');
    INSERT INTO account (id, name, currency, bank, closed, depot, loan) VALUES
      (4, 'Bargeld', 'EUR', NULL, 0, 0, 0),
      (5, 'Altes Sparbuch', 'EUR', NULL, 1, 0, 0),
      (6, 'Huslån', 'NOK', 'DNB', 0, 0, 1),
      (7, 'Depot', 'EUR', 'N26', 0, 1, 0),
      (8, 'Dollarkonto', 'USD', NULL, 1, 0, 0);
    INSERT INTO category (id, parent_id, name_de, name_no) VALUES
      (1, NULL, 'Haushalt', 'Husholdning'),
      (2, 1, 'Lebensmittel', 'Dagligvarer'),
      (3, NULL, 'Gehalt', 'Lønn');
    INSERT INTO payee (id, name) VALUES (1, 'Rema 1000'), (2, 'Kiwi'), (3, 'Arbeitgeber AS');
  `);
  let txn = 0;
  const add = (
    date: string,
    payee: number | null,
    legs: [number, number, string | null][],
    splits: [number, number, string][] = [],
    // An account's opening balance in KMyMoney, as the conversion keeps it
    // (US-50).
    source: "history" | "opening" = "history",
  ) => {
    txn += 1;
    db.prepare("INSERT INTO txn (id, date, payee_id) VALUES (?, ?, ?)").run(txn, date, payee);
    for (const [account, amount, text] of legs) {
      db.prepare(
        "INSERT INTO leg (txn_id, account_id, amount, statement_text, source) VALUES (?, ?, ?, ?, ?)",
      ).run(txn, account, amount, text, source);
    }
    for (const [category, amount, currency] of splits) {
      db.prepare(
        "INSERT INTO split (txn_id, category_id, amount, currency) VALUES (?, ?, ?, ?)",
      ).run(txn, category, amount, currency);
    }
  };
  const { dnbCurrent, dnbSavings, n26, cash, oldSavings, houseLoan, oldDollars } = ACCOUNTS;
  db.exec("BEGIN");
  add("2020-01-01", 3, [[dnbCurrent, 50_000_00, "ARBEITGEBER AS"]], [[3, 50_000_00, "NOK"]]);
  for (let day = 0; day < DAILY_PURCHASES; day++) {
    const date = new Date(Date.UTC(2020, 0, 2 + day)).toISOString().slice(0, 10);
    add(date, 1, [[dnbCurrent, -100_00, "REMA 1000 OSLO"]], [[2, -100_00, "NOK"]]);
  }
  add(
    "2020-02-15",
    2,
    [[dnbCurrent, -300_00, "KIWI MAJORSTUEN"]],
    [
      [2, -200_00, "NOK"],
      [1, -100_00, "NOK"],
    ],
  );
  add("2020-01-01", null, [[n26, 1_000_00, null]], [], "opening");
  // 500 EUR at the bank's rate, 5,750 NOK on the other side.
  add("2020-05-02", null, [
    [n26, -500_00, "Überweisung an DNB"],
    [dnbCurrent, 5_750_00, "Overføring fra N26"],
  ]);
  add("2020-01-01", null, [[dnbSavings, 10_000_00, null]], [], "opening");
  add("2020-01-01", null, [[cash, 20_00, null]], [], "opening");
  add("2004-12-30", null, [[oldSavings, 10_00, null]], [], "opening");
  add("2005-01-10", null, [[oldSavings, -10_00, null]]);
  // A currency only a closed account is in (US-76).
  add("2008-03-01", null, [[oldDollars, 75_00, null]]);
  add("2009-06-30", null, [[oldDollars, -75_00, null]]);
  add("2020-01-01", null, [[houseLoan, -2_000_000_00, null]], [], "opening");
  // The depot (US-61): 10 units of Weltfonds held, bought for 1,000 EUR,
  // 25 EUR distributed, 120 EUR its latest price; Altfonds bought for
  // 500 EUR and sold for 600 EUR. Their money passed through no account.
  db.prepare(
    "INSERT INTO security (id, name, currency, isin) VALUES (1, 'Weltfonds', 'EUR', ?), (2, 'Altfonds', 'EUR', ?)",
  ).run(FUND_ISIN, SOLD_FUND_ISIN);
  db.exec(
    "INSERT INTO price (security_id, date, currency, numerator, denominator) VALUES (1, '2024-12-31', 'EUR', 120, 1)",
  );
  const trade = (date: string, security: number, kind: string, units: number, amount: number) => {
    add(date, null, []);
    db.prepare(
      "INSERT INTO trade (txn_id, depot_id, security_id, kind, units, amount, currency) VALUES (?, ?, ?, ?, ?, ?, 'EUR')",
    ).run(txn, ACCOUNTS.depot, security, kind, units, amount);
  };
  trade("2021-03-01", 1, "buy", 10_000_000, 1_000_00);
  trade("2021-04-01", 2, "buy", 5_000_000, 500_00);
  trade("2022-04-01", 2, "sell", -5_000_000, -600_00);
  trade("2023-05-02", 1, "dividend", 0, 25_00);
  db.exec("COMMIT");
  db.close();
}
