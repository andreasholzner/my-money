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

**Leg**:
What one transaction does to one of the owner's accounts: its amount in that account's currency, and, when imported, the line of that account's statement it was read from. A transaction has one leg, or two when it is a transfer. Not a part of a transaction in one category, which is a split.
_German_: Kontobewegung
_Norwegian_: kontobevegelse
_Avoid_: Side, posting, split, line

**Cutover**:
The switch from KMyMoney to statement import: transactions up to 31.12.2024 are taken over from KMyMoney as they are, transactions from 1.1.2025 come from imported statements.
_German_: Umstellung
_Norwegian_: overgang
_Avoid_: Migration, go-live

**Transfer**:
Money moved between two of the user's own accounts, possibly in different currencies: one movement made of two legs, one on each account's statement. Never counted as income or spending.
_German_: Umbuchung
_Norwegian_: overføring
_Avoid_: Payment, transaction pair

**Proposed transfer**:
A leg the app could not match by itself, as more than one leg on another account fits it, or one in another currency only roughly: shown with its candidates for the user to confirm one or reject them all.
_German_: vorgeschlagene Umbuchung
_Norwegian_: foreslått overføring
_Avoid_: Ambiguous transfer, transfer suggestion

**Open transfer**:
A transfer whose leg on one account is imported while the other account's statement with the matching leg is not yet.
_German_: offene Umbuchung
_Norwegian_: åpen overføring
_Avoid_: Pending transfer, unmatched transaction

**Derived transaction**:
A transaction the app books from other facts rather than reading it from a statement of its account: the leg of a transfer on an account whose statements are not imported, or the remainder of such an account when it is closed, booked as its result, a gain or a loss. Marked as derived and never entered by hand; on an account without imported statements, it gives way to the imported transactions once a statement of that account covering its day is imported, and is booked again for the days no imported statement covers, as between BHW's yearly statements.
_German_: abgeleitete Buchung
_Norwegian_: avledet transaksjon
_Avoid_: Manual entry, synthetic transaction, booking

**Exchange cost**:
The difference between the two legs of a transfer in different currencies, valued at the day's reference rate: what the bank's exchange rate cost (or rarely gained). Not recorded: a transfer keeps the rate the bank used, and only the fees a statement prints are spending; a report may work it out from the two legs.
_German_: Wechselkurskosten
_Norwegian_: vekslingskostnad
_Avoid_: Fee, FX loss, spread

**Fact**:
What a statement says about a transaction or an account: dates (the booking date, and where printed the date of use and the value date), amount, statement text and the details printed with it, balance. Comes only from statements, or from KMyMoney for the time before the cutover, and is never changed by the user.
_German_: Fakt
_Norwegian_: faktum
_Avoid_: Raw data, source data

**Interpretation**:
What the user decides about the facts: category, payee, splits, whether two legs form a transfer, accepting a failed check of a statement that nothing can fix, how a document the app did not recognize is filed, or a bank document it did that the user refiled. Set or changed only through the app's controls, never by editing text. How the app files a statement it recognized (bank, account, period) is read from the document, like a fact: a wrong one is fixed by fixing the recognizer, not by refiling. Which account it goes under follows the number it prints: correcting an account's number, which the user may, moves the statement without changing what was read from it.
_German_: Auslegung
_Norwegian_: tolkning
_Avoid_: Annotation, metadata, user data

**Category**:
The kind of income or expense a transaction is assigned to, used for looking back at spending. One set of categories serves all currencies; each category has a German and a Norwegian name, and is at the top or under another, to any depth. The user can create, rename, move, merge and delete categories. An interpretation, set automatically, proposed for the user to confirm, or set by the user; one set automatically or proposed is the app's guess, marked as such until the user changes or confirms it. For January–March 2025 a category may also be taken over from KMyMoney, marked as such. The user's category beats KMyMoney's, and KMyMoney's beats the app's guess. A transaction split into parts has a category for each part, and the parts always add up to its amount.
_German_: Kategorie
_Norwegian_: kategori
_Avoid_: Characterization, classification

**Categorization**:
What the app works out itself to sort each transaction: its payee from the statement text, whether it is a transfer, matched or proposed, and its category, set automatically or proposed. Worked out anew after every change to the ledger, from all of it; it gives way wherever the user set something, and is marked as the app's until the user changes or confirms it.
_German_: Kategorisierung
_Norwegian_: kategorisering
_Avoid_: Guess, inference, derivation, automatic interpretation

**Security**:
A stock or fund held in a depot, tracked with quantity, price history, cost basis and market value over time, not only as a money amount.
_German_: Wertpapier
_Norwegian_: verdipapir
_Avoid_: Investment, share, asset

**Depot**:
An account that holds only securities, counted in units, never money. The money the bank keeps for it is in its cash account.
_German_: Depot
_Norwegian_: depot
_Avoid_: Portfolio, investment account, brokerage account

**Cash account**:
The account in which a bank keeps a depot's money: buys are paid from it, sales and distributions paid into it, the bank's and the advisor's fees charged on it. An account like any other, usually with statements of its own; where it has none, as the DNB aksjesparekonto's, a sale's money is read from its receipt, a dividend's from VPS's notice of payment or DNB's payslip; where its last statement is on paper only, as Diba Extra's for the ING DiBa depot, a trade's money is read from its trade notice, income from its notice of income. Where the bank keeps no money for the depot, as Union Investment for the Riester contract, the import makes one, without statements, that the depot's own bookings pass through and leave at 0,00: a fee is paid by selling units into it, an allowance comes into it to buy units.
_German_: Verrechnungskonto
_Norwegian_: oppgjørskonto
_Avoid_: Settlement account, brokerage account, deposit account

**Trade**:
A security bought, sold, added or removed in a depot: one transaction with the security and its units on the depot and, for a buy or a sale, the money on its cash account, or for a savings plan's buy on the account that paid for it. A distribution is one too, naming its security without moving units; its money is income, categorized as any. Not a transfer.
_German_: Wertpapiergeschäft
_Norwegian_: handel
_Avoid_: Order, transaction, deal

**Lot**:
Units of a security that came into a depot together, by a buy or an addition, with what is left of them and of their cost. A sale or a removal takes its units from the security's oldest lots in that depot first (first in, first out), never from another depot's. A lot whose cost was worked out rather than printed, units added without a value or the units of a month of Minveo's that does not add up, is marked as worked out.
_German_: Posten
_Norwegian_: post
_Avoid_: Tranche, batch

**Depot booking**:
What a depot import booked from a bank's documents: a transaction it made, with its legs, its trade and its payee, or a trade it added to a transaction a statement booked. Kept by the import that booked it under a key saying all it books: it stays as it is, with what the owner set on it, while the import books the same, and is taken out once the import no longer does. A payslip's salary, booked beside the lot it pays for, is one too, though it moves no units. Never shown in the app.
_German_: Depotbuchung
_Norwegian_: depotføring
_Avoid_: Booking (alone: a transaction), import, claim

**Depot import**:
One bank's documents of its depots, each read once from the archive, and what they say booked on the depots as depot bookings, with what they say the depots do not hold as depot mismatches. Worked out anew at the end of each change, once the statements are imported: Minveo's, DNB's, ING DiBa's and Union Investment's, in that order.
_German_: Depotimport
_Norwegian_: depotimport
_Avoid_: Importer (alone: who booked a depot booking)

**Depot mismatch**:
What a bank's document says of a depot that the ledger does not hold: a security's units on a day, the cash account's balance, or a sale's gain. Listed among the things to do until the ledger holds what the document says.
_German_: Depotabweichung
_Norwegian_: depotavvik

**Cost basis**:
What the units a depot holds of a security cost: the money paid for their lots with the charges, in the currency of the depot's cash account; units added without a value cost nothing.
_German_: Anschaffungskosten
_Norwegian_: inngangsverdi
_Avoid_: Book value, purchase price, average cost

**Charge**:
A split beside a trade whose money the holdings count in the trade's: KMyMoney's load or fees on a buy, the bank's fees on a sale, or every split beside a trade in another currency than its depot's, whose money is what its account paid or received. Not spending as well. A trade read from a document has its charges in its money and no split for them.
_German_: Nebenkosten
_Norwegian_: kostnader
_Avoid_: Fee (alone: the bank's fees), cost

**Realized gain**:
What a sale brought, less its charges, minus the cost of the lots it takes; negative for a loss. Units removed without a value bring nothing. Information only for the aksjesparekonto, where a sale is not taxed.
_German_: realisierter Gewinn
_Norwegian_: realisert gevinst
_Avoid_: Profit, return, capital gain

**Market value**:
What the units a depot holds of a security are worth at its latest price, in the currency of the depot's cash account: a price in another currency is converted at the rate of its day. A depot's market value is that of all its securities, and counts in the net worth as an account's balance does.
_German_: Kurswert
_Norwegian_: markedsverdi
_Avoid_: Balance, worth, valuation

**Unrealized gain**:
The market value of the units held less their cost basis; negative for a loss. With the realized gains and the distributions it makes a security's total gain.
_German_: nicht realisierter Gewinn
_Norwegian_: urealisert gevinst
_Avoid_: Paper profit, return

**Price**:
The value of one unit of a security on a date, in the currency it is printed in. Taken from the history or from a statement or bank document that prints one, which it names as where it came from; otherwise from an online source, and only as a last resort entered by the user. The history's is kept over a document's for the same day, and of two documents the one filed first. An online one is fetched from Yahoo Finance, which knows the security by its ISIN, and counts only on a day without one from the history or a document. One entered by hand, on the security's page and in its currency, counts only on a day none of the others has one for.
_German_: Kurs
_Norwegian_: kurs
_Avoid_: Quote, rate, valuation

**Reconciliation**:
Checking the ledger against a statement: the ledger's balance for that account must match the statement's opening and closing balance, so a missing or wrong transaction is found automatically. For a depot, a month's trades must add up to the change in each security's units between the month ends its cash account's statements print; a month that does not is unreconciled.
_German_: Abgleich
_Norwegian_: avstemming
_Avoid_: Verification, matching, balance check

**Payee**:
The other party of a transaction (shop, employer, person), as a clean name derived from the statement text: one shop is one payee whatever branch or card appears in the text, and a payment through an intermediary (Vipps, PayPal) has the party behind it as payee. The user can rename and merge payees, all but generic ones. The main clue for assigning a category automatically.
_German_: Empfänger
_Norwegian_: mottaker
_Avoid_: Merchant, counterparty, recipient

**Intermediary**:
A payment service between the user and the party paid, Vipps or PayPal. Where the statement text names the party behind it, that party is the payee; where it does not, the intermediary is, marked as one, and its transactions are never categorized from its history.
_German_: Vermittler
_Norwegian_: mellomledd
_Avoid_: Payment provider, middleman

**Generic payee**:
A payee standing for many parties, such as KMyMoney's "Supermarked" for every grocery shop, marked as such by the user. What KMyMoney's payees teach for it is not learned: an imported transaction gets the payee its own statement text leads to, while the history keeps the generic payee. Never merged.
_German_: Sammelempfänger
_Norwegian_: samlemottaker
_Avoid_: Catch-all payee, placeholder payee

**Statement text**:
The description of a transaction exactly as printed on the statement, kept unchanged next to the payee derived from it.
_German_: Buchungstext
_Norwegian_: transaksjonstekst
_Avoid_: Memo, description, notes

**Bank document**:
Any document from a bank that is not a statement, such as an annual tax summary, a change of terms or a notice about a security. Kept in the statement archive, filed by bank and, where it concerns one, by account.
_German_: Bankdokument
_Norwegian_: bankdokument
_Avoid_: Letter (one type of bank document only), attachment, file

**Fee statement**:
A bank document listing the fees charged, and on Norwegian accounts the interest paid, on an account or a depot over a year or a quarter. A type of bank document, not a statement: it has no balances and no transactions to import.
_German_: Entgeltaufstellung
_Norwegian_: gebyroppgave
_Avoid_: Statement of fees, fee report

**Letter**:
A bank document that is none of the other types of bank document, such as a notice that a fixed-term deposit ends or news about the online bank. Never means bank documents in general.
_German_: Brief
_Norwegian_: brev
_Avoid_: Message, notice, mail

**Statement archive**:
The collection of all statements as PDFs, kept together with the ledger and filed by bank, account and period as soon as a statement is uploaded. Replaces the folder hierarchy the user used to maintain by hand.
_German_: Kontoauszugsarchiv
_Norwegian_: kontoutskriftsarkiv
_Avoid_: Download folder

**Document to file**:
An uploaded document the app could not file by itself: one it did not recognize, a statement whose number belongs to no account, or one filed by hand under an account the ledger no longer has; or a filed one the owner sent back from the statement archive. Kept whole in a list until the owner files it or deletes it; filing it by hand is an interpretation.
_German_: abzulegendes Dokument
_Norwegian_: dokument til arkivering
_Avoid_: Inbox, unrecognized file, pending document

**Current account**:
An everyday account that salary comes into and card payments and transfers go out of; the accounts whose statements arrive monthly and drive most imports.
_German_: Girokonto
_Norwegian_: brukskonto
_Avoid_: Main account, checking account

**Net worth**:
What the owner has in one currency: the balances of all their accounts in it added up, a loan's counting negative. Shown per currency on the overview, for the currencies an open account is in, or all of them while the closed accounts are shown; depots count once their securities are valued.
_German_: Vermögen
_Norwegian_: formue
_Avoid_: Total, wealth, sum of balances

**Reporting currency**:
The currency in which totals across accounts and categories are shown; switchable between NOK and EUR, converting amounts in other currencies.
_German_: Berichtswährung
_Norwegian_: rapporteringsvaluta
_Avoid_: Base currency, main currency

**Counted amount**:
An amount a report counts on one day, as income or as spending, in the reporting currency at that day's rate: a part of a transaction in its category, or a leg without a category that is neither a transfer nor proposed as one, nor an opening balance, nor derived, nor on a depot or of a trade. One whose rate is missing counts without its value, and its currency is named.
_German_: gezählter Betrag
_Norwegian_: medregnet beløp
_Avoid_: Posting, entry, line, item

**Backup binary**:
The owner's own command-line program on the notebook that pulls the backup from the app into a folder that borg backs up, by hand or from cron. The only way a backup is made: the app never sends one by itself.
_German_: Sicherungsprogramm
_Norwegian_: sikkerhetskopiprogram
_Avoid_: Backup script, backup client, sync

**Backup folder**:
The folder on the notebook that the backup binary pulls into: it always holds exactly the latest complete backup, the ledger's snapshot, the beancount file and every statement and bank document, laid out so that it can be copied back onto the app's volume as it is. Older states are borg's.
_German_: Sicherungsordner
_Norwegian_: sikkerhetskopimappe
_Avoid_: Target, backup directory, mirror

**API key**:
A secret the owner gives to one of their own programs, such as the backup binary, so it can do its job in the app without logging in. It opens only what such programs need, never the app itself. There is one at a time: the owner makes it in the app, sees it only once, and making a new one ends the old.
_German_: API-Schlüssel
_Norwegian_: API-nøkkel
_Avoid_: Service key, token, password
