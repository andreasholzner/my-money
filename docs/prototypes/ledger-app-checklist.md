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

## Results

Both were tested on 2026-12-16 with the same dummy data. Prototypes and full findings are on branches `prototype/wealthfolio` and `prototype/sure`, in `docs/prototypes/<name>/FINDINGS.md`.

| # | Check | Wealthfolio 3.13.1 | Sure 2026.12.9 |
|---|---|---|---|
| 1 | Looking back at spending | ✅ | ✅ (yearly category trend is a preview feature) |
| 2 | Categorizing in the UI | ✅ two taps on the phone | ✅ three taps; also learns categories from history |
| 3 | Securities, incl. sold | ✅ closed positions, price history, cost basis | ⚠️ sold positions only as realized gains; Yahoo rate limits during bulk import |
| 4 | Categories, reporting currency, transfers | ⚠️ one rate per report; transfer shown as two rows | ✅ rate per transaction date; transfer shown as one row once matched |
| 5 | Programmatic import | ✅ unofficial internal API | ✅ public API; no account or cash-transfer creation; slow |
| 6 | Reconciliation | ✅ running balance | ✅ balance by date plus statement reconciliation and coverage |
| 7 | TOTP | ❌ needs an OIDC provider | ✅ TOTP and passkeys |
| 8 | Hosting | ✅ 1 container, ~30 MB, 0.4 s cold start | ⚠️ 4 processes, ~1.2 GB, 19 s cold start |
| 9 | Backup and restore | ✅ | ✅ |
| 10 | Budgets | ✅ | ✅ |

Owner's impression of Wealthfolio (2026-12-16): unfamiliar, and focused more on securities than on ordinary bank accounts.

Neither fails the gate. The owner nevertheless chose an own app (2026-12-17), overriding the rule above on purpose: see [ADR-0004](../adr/0004-own-app.md).
