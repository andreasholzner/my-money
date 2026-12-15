# my-money

Personal finance record keeping for one household: bank statements in, a reconciled record of every transaction out, viewable on desktop and phone.

## Language

Each term lists its German and Norwegian equivalents; the user may use any of the three languages, and all mean the same concept. Agents write the English term; German and Norwegian are accepted as input only. When the user asks for clarification, agents add the German term next to the English one.

**Ledger**:
The single source of truth for all accounts and transactions since 2005; a small set of files that is easy to back up. It accumulates: imports add to it, and it cannot be recreated from the statements alone.
_German_: Haushaltsbuch
_Norwegian_: husholdningsregnskap
_Avoid_: Database, book, file

**Statement**:
A document from a bank covering one account over one period, with opening balance, transactions and closing balance. Always means the bank's document, never an entry in the ledger.
_German_: Kontoauszug
_Norwegian_: kontoutskrift
_Avoid_: Export, bank file

**Transaction**:
One movement of money recorded in the ledger, taken from a statement (or from the converted history).
_German_: Buchung
_Norwegian_: transaksjon
_Avoid_: Statement, booking, entry, Umsatz

**Category**:
The kind of income or expense a transaction is assigned to, used for looking back at spending. One set of categories serves all currencies. The only thing the user sets by hand, and only through a UI, never by editing text.
_German_: Kategorie
_Norwegian_: kategori
_Avoid_: Characterization, classification

**Security**:
A stock or fund held in a depot, tracked with quantity, price history, cost basis and market value over time, not only as a money amount.
_German_: Wertpapier
_Norwegian_: verdipapir
_Avoid_: Investment, share, asset

**Reconciliation**:
Checking the ledger against a statement: the ledger's balance for that account must match the statement's opening and closing balance, so a missing or wrong transaction is found automatically.
_German_: Abgleich
_Norwegian_: avstemming
_Avoid_: Verification, matching, balance check

**Payee**:
The other party of a transaction (shop, employer, person), as named on the statement. The main clue for assigning a category automatically.
_German_: Empfänger
_Norwegian_: mottaker
_Avoid_: Merchant, counterparty, recipient

**Statement archive**:
The user's ownCloud-synced folder hierarchy where all statements are kept as PDFs, one folder per bank, all accounts of a bank together.
_German_: Kontoauszugsarchiv
_Norwegian_: kontoutskriftsarkiv
_Avoid_: Download folder

**Current account**:
An everyday account that salary comes into and card payments and transfers go out of; the accounts whose statements arrive monthly and drive most imports.
_German_: Girokonto
_Norwegian_: brukskonto
_Avoid_: Main account, checking account

**Reporting currency**:
The currency in which totals across accounts and categories are shown; switchable between NOK and EUR, converting amounts in other currencies.
_German_: Berichtswährung
_Norwegian_: rapporteringsvaluta
_Avoid_: Base currency, main currency
