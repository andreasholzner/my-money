# Prototype: ledger application (Sure vs. Wealthfolio)

Decides the open choice in ADR-0003. Both apps run locally, loaded with **dummy data shaped like the real history** (never real data: see the Privacy section of `finance.md`). Each prototype lives on its own `prototype/<name>` branch.

Dummy data should include: a NOK current account (DNB-like) and a EUR current account (N26-like) over a few years; transfers between them; split transactions; recurring payees; one stock and one fund in NOK and one security in EUR, bought and fully sold in the past.

## Gate: failing any of these rules the app out

1. **Looking back at spending:** category totals over time and drilling down into a category, on the phone and on the desktop.
2. **Categorizing in the UI:** change a transaction's category with taps on the phone; a list of uncategorized / to-review transactions.
3. **Securities in several currencies:** holdings in NOK and EUR, including fully sold ones, with quantities, price history, cost basis and value over time.

## Very important

4. **One set of categories for all currencies,** with a switchable reporting currency (NOK ↔ EUR, converted at historical rates). A NOK↔EUR transfer shows as one transfer.

## Also checked

5. **Programmatic import:** push transactions including splits and payees from a script (Sure: REST API; Wealthfolio: CSV or its internal API).
6. **Reconciliation:** read an account's balance on a given date back out, for comparison with a statement.
7. **Login with TOTP:** built in (Sure), or the effort of a login provider in front (Wealthfolio).
8. **Hosting:** can it run as one machine that stops when idle; cold-start time; estimated monthly cost, stopping and always-on.
9. **Backup and restore:** how a complete backup is taken and restored.
10. **Budgets** (nice-to-have): do they exist.

## Outcome

An own app wins only if both apps fail the gate, or each fails several of the other points. Record the result in a new ADR that settles ADR-0003.

## Results so far

- **Wealthfolio** (3.13.1, tested 2026-12-16): passes the gate. Point 4 only partly: reports convert at one rate per period, and a transfer shows as two linked rows. Point 7 fails: no built-in TOTP, so an OIDC provider is needed. Prototype and findings: branch `prototype/wealthfolio`, `docs/prototypes/wealthfolio/FINDINGS.md`.
- **Sure**: not yet tested.
