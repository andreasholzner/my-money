# my-money — Requirements & User Stories

## Purpose

A personal ledger for one household that replaces KMyMoney: bank statements are uploaded as PDFs and imported, transactions are categorized with as little work as possible, every account is reconciled against its statements, and the result can be looked at on desktop and phone.

- **In scope:** the owner's current, savings and securities accounts at DNB, N26, DKB, VPS and Union Investment; the history converted from KMyMoney; the statements and bank documents themselves; reports on spending and investments.
- **Out of scope:** cash spending; other users; online banking access; tax returns.

Related: [GLOSSARY.md](../GLOSSARY.md) for the terms used here, [adr/](adr/) for the decisions, [prototypes/ledger-app-checklist.md](prototypes/ledger-app-checklist.md) for the evaluation of Sure and Wealthfolio, [finance.md](../finance.md) for the original brainstorm.

**Guiding requirements**

- **Statements own the facts.** Dates, amounts, statement texts and balances come only from statements (or KMyMoney up to 31.12.2024) and are never edited ([ADR-0008](adr/0008-facts-come-only-from-statements.md)).
- **The owner sets only interpretations, through controls.** Categories, payees, splits, transfers and filing are changed in the UI, never by editing text.
- **Automatic where unambiguous, review otherwise.** The app decides by itself only when there is one possible answer, marks what it decided, and asks about everything else.
- **Everything works on the phone.** Every task can be done on the phone, with less comfort than on the desktop accepted ([ADR-0006](adr/0006-dioxus-spa.md)).
- **German and Norwegian.** Every text the app shows exists in both languages; bank texts are never translated.
- **Nothing runs on a schedule.** The app works only when it is used, fetches data on demand and never notifies; it shows what needs doing when opened ([ADR-0007](adr/0007-fly-io-stop-when-idle-sqlite.md)).
- **Real data stays private.** Real statements and the KMyMoney file never go into the repo; tests use dummy data shaped like the real one.

## Actors

- **The owner** — a German living in Norway, the app's only user; uploads statements every few months, categorizes and looks back on desktop and phone, and pulls backups from the notebook.

## Scheduling

Tracks progress on work that spans several dependent stories: each step names the stories it covers and why it comes where it does. Only what is not yet done is listed: a step leaves this table when its stories ship. Each story's own state is recorded with the story and in the [story index](#story-index) below.

No work spanning several stories is pending.

## Story index

**State:** ✅ done · 🚧 in progress · 📋 planned · ⏳ backlog (not planned but not descoped) · 🚫 de-scoped

Stories are grouped by the part of the workflow they are about; a story's ID never changes.

| ID                                                            | State | Story                                        | Area                              |
|---------------------------------------------------------------|-------|----------------------------------------------|-----------------------------------|
| [US-1](#us-1--deploy-the-app-to-flyio)                        | ✅    | Deploy the app to Fly.io                     | [Platform](#platform)             |
| [US-2](#us-2--log-in-with-a-password)                         | ✅    | Log in with a password                       | [Platform](#platform)             |
| [US-3](#us-3--second-factor-with-totp)                        | ✅    | Second factor with TOTP                      | [Platform](#platform)             |
| [US-4](#us-4--recovery-codes)                                 | ✅    | Recovery codes                               | [Platform](#platform)             |
| [US-5](#us-5--stay-logged-in-per-device)                      | ✅    | Stay logged in per device                    | [Platform](#platform)             |
| [US-6](#us-6--use-the-app-on-the-phone)                       | ✅    | Use the app on the phone                     | [Platform](#platform)             |
| [US-7](#us-7--switch-between-german-and-norwegian)            | ✅    | Switch between German and Norwegian          | [Platform](#platform)             |
| [US-8](#us-8--backup-endpoint)                                | ✅    | Backup endpoint                              | [Platform](#platform)             |
| [US-9](#us-9--open-format-export-in-the-backup)               | ✅    | Open-format export in the backup             | [Platform](#platform)             |
| [US-10](#us-10--backup-binary-on-the-notebook)                | ✅    | Backup binary on the notebook                | [Platform](#platform)             |
| [US-11](#us-11--things-to-do)                                 | ✅    | Things to do                                 | [Platform](#platform)             |
| [US-12](#us-12--remind-of-an-overdue-backup)                  | ✅    | Remind of an overdue backup                  | [Platform](#platform)             |
| [US-13](#us-13--convert-kmymoney-accounts-and-transactions)   | ✅    | Convert KMyMoney accounts and transactions   | [History](#history)               |
| [US-14](#us-14--categories-in-german-and-norwegian)           | ✅    | Categories in German and Norwegian           | [History](#history)               |
| [US-15](#us-15--map-kmymoneys-categories)                     | ✅    | Map KMyMoney's categories                    | [History](#history)               |
| [US-16](#us-16--browse-accounts-and-transactions)             | ✅    | Browse accounts and transactions             | [History](#history)               |
| [US-17](#us-17--upload-statements-in-a-batch)                 | ✅    | Upload statements in a batch                 | [Statements](#statements)         |
| [US-18](#us-18--recognize-uploaded-documents)                 | ✅    | Recognize uploaded documents                 | [Statements](#statements)         |
| [US-19](#us-19--ask-when-recognition-fails)                   | ✅    | Ask when recognition fails                   | [Statements](#statements)         |
| [US-20](#us-20--statement-archive)                            | ✅    | Statement archive                            | [Statements](#statements)         |
| [US-21](#us-21--file-bank-documents)                          | ✅    | File bank documents                          | [Statements](#statements)         |
| [US-22](#us-22--refile-a-document)                            | ✅    | Refile a document                            | [Statements](#statements)         |
| [US-23](#us-23--import-dnb-current-account-statements)        | ✅    | Import DNB current account statements        | [Statements](#statements)         |
| [US-24](#us-24--import-dnb-savings-account-statements)        | ✅    | Import DNB savings account statements        | [Statements](#statements)         |
| [US-25](#us-25--import-n26-statements)                        | ✅    | Import N26 statements                        | [Statements](#statements)         |
| [US-26](#us-26--import-dkb-statements)                        | ✅    | Import DKB statements                        | [Statements](#statements)         |
| [US-27](#us-27--import-a-statement-only-once)                 | ✅    | Import a statement only once                 | [Statements](#statements)         |
| [US-28](#us-28--re-import-after-an-importer-fix)              | ✅    | Re-import after an importer fix              | [Statements](#statements)         |
| [US-29](#us-29--check-the-importers-against-kmymoney)         | ✅    | Check the importers against KMyMoney         | [Statements](#statements)         |
| [US-30](#us-30--show-missing-statements)                      | ✅    | Show missing statements                      | [Statements](#statements)         |
| [US-31](#us-31--check-a-statements-completeness)              | ✅    | Check a statement's completeness             | [Reconciliation](#reconciliation) |
| [US-32](#us-32--check-continuity-between-statements)          | ✅    | Check continuity between statements          | [Reconciliation](#reconciliation) |
| [US-33](#us-33--check-the-first-statement-against-kmymoney)   | ✅    | Check the first statement against KMyMoney   | [Reconciliation](#reconciliation) |
| [US-34](#us-34--flag-unreconciled-statements)                 | ✅    | Flag unreconciled statements                 | [Reconciliation](#reconciliation) |
| [US-35](#us-35--derive-the-payee-from-the-statement-text)     | ✅    | Derive the payee from the statement text     | [Categorizing](#categorizing)     |
| [US-36](#us-36--look-through-intermediaries)                  | ✅    | Look through intermediaries                  | [Categorizing](#categorizing)     |
| [US-37](#us-37--rename-and-merge-payees)                      | ✅    | Rename and merge payees                      | [Categorizing](#categorizing)     |
| [US-38](#us-38--categorize-unambiguous-payees-automatically)  | ✅    | Categorize unambiguous payees automatically  | [Categorizing](#categorizing)     |
| [US-39](#us-39--propose-a-category)                           | ✅    | Propose a category                           | [Categorizing](#categorizing)     |
| [US-40](#us-40--to-review-list)                               | ✅    | To-review list                               | [Categorizing](#categorizing)     |
| [US-41](#us-41--set-a-category-with-taps)                     | ✅    | Set a category with taps                     | [Categorizing](#categorizing)     |
| [US-42](#us-42--split-a-transaction)                          | ✅    | Split a transaction                          | [Categorizing](#categorizing)     |
| [US-43](#us-43--create-and-rename-categories)                 | ✅    | Create and rename categories                 | [Categorizing](#categorizing)     |
| [US-44](#us-44--match-transfers-in-one-currency)              | ✅    | Match transfers in one currency              | [Transfers](#transfers)           |
| [US-45](#us-45--exchange-rates-on-demand)                     | ✅    | Exchange rates on demand                     | [Transfers](#transfers)           |
| [US-46](#us-46--match-transfers-between-currencies)           | ✅    | Match transfers between currencies           | [Transfers](#transfers)           |
| [US-47](#us-47--review-proposed-transfers)                    | ✅    | Review proposed transfers                    | [Transfers](#transfers)           |
| [US-48](#us-48--open-transfers)                               | ✅    | Open transfers                               | [Transfers](#transfers)           |
| [US-49](#us-49--record-the-exchange-cost)                     | 🚫    | Record the exchange cost                     | [Transfers](#transfers)           |
| [US-50](#us-50--spending-by-category)                         | ✅    | Spending by category                         | [Looking back](#looking-back)     |
| [US-51](#us-51--drill-down-into-a-category)                   | ✅    | Drill down into a category                   | [Looking back](#looking-back)     |
| [US-52](#us-52--category-trends)                              | ✅    | Category trends                              | [Looking back](#looking-back)     |
| [US-53](#us-53--switch-the-reporting-currency)                | ✅    | Switch the reporting currency                | [Looking back](#looking-back)     |
| [US-54](#us-54--convert-kmymoney-securities)                  | 🚫    | Convert KMyMoney securities                  | [Securities](#securities)         |
| [US-55](#us-55--import-vps-statements)                        | ✅    | Import VPS statements                        | [Securities](#securities)         |
| [US-56](#us-56--import-union-investment-statements)           | ✅    | Import Union Investment statements           | [Securities](#securities)         |
| [US-57](#us-57--holdings-with-fifo-cost-basis)                | ✅    | Holdings with FIFO cost basis                | [Securities](#securities)         |
| [US-58](#us-58--prices-from-statements)                       | ✅    | Prices from statements                       | [Securities](#securities)         |
| [US-59](#us-59--prices-on-demand)                             | ✅    | Prices on demand                             | [Securities](#securities)         |
| [US-60](#us-60--enter-a-price-by-hand)                        | ✅    | Enter a price by hand                        | [Securities](#securities)         |
| [US-61](#us-61--table-of-all-securities)                      | ✅    | Table of all securities                      | [Securities](#securities)         |
| [US-62](#us-62--securities-as-a-graph)                        | ✅    | Securities as a graph                        | [Securities](#securities)         |
| [US-63](#us-63--check-old-statements-against-kmymoney)        | ✅    | Check old statements against KMyMoney        | [Statements](#statements)         |
| [US-64](#us-64--check-the-årsoppgave)                         | ⏳    | Check the årsoppgave                         | [Statements](#statements)         |
| [US-65](#us-65--tax-figures)                                  | ⏳    | Tax figures                                  | [Securities](#securities)         |
| [US-66](#us-66--log-in-with-a-passkey)                        | ⏳    | Log in with a passkey                        | [Platform](#platform)             |
| [US-67](#us-67--richer-visualizations)                        | ⏳    | Richer visualizations                        | [Looking back](#looking-back)     |
| [US-68](#us-68--budgets)                                      | ⏳    | Budgets                                      | [Looking back](#looking-back)     |
| [US-69](#us-69--holdings-in-the-beancount-export)             | ✅    | Holdings in the beancount export             | [Securities](#securities)         |
| [US-70](#us-70--overview-of-my-finances)                      | ✅    | Overview of my finances                      | [Looking back](#looking-back)     |
| [US-71](#us-71--search-all-transactions)                      | ⏳    | Search all transactions                      | [Looking back](#looking-back)     |
| [US-72](#us-72--menu-in-the-header)                           | ✅    | Menu in the header                           | [Platform](#platform)             |
| [US-73](#us-73--expand-only-transactions-with-details)        | ✅    | Expand only transactions with details        | [History](#history)               |
| [US-74](#us-74--wider-transaction-rows-on-the-desktop)        | ✅    | Wider transaction rows on the desktop        | [History](#history)               |
| [US-75](#us-75--overview-ordered-by-recent-activity)          | ✅    | Overview ordered by recent activity          | [Looking back](#looking-back)     |
| [US-76](#us-76--net-worth-only-in-currencies-in-use)          | ✅    | Net worth only in currencies in use          | [Looking back](#looking-back)     |
| [US-77](#us-77--reload-into-a-new-deployment)                 | ✅    | Reload into a new deployment                 | [Platform](#platform)             |
| [US-78](#us-78--remind-of-commits-not-deployed)               | ✅    | Remind of commits not deployed               | [Platform](#platform)             |
| [US-79](#us-79--recognize-documents-of-all-banks)             | ✅    | Recognize documents of all banks             | [Statements](#statements)         |
| [US-80](#us-80--accounts-without-imported-statements)         | ✅    | Accounts without imported statements         | [Transfers](#transfers)           |
| [US-81](#us-81--import-bhw-statements)                        | ✅    | Import BHW statements                        | [Statements](#statements)         |
| [US-82](#us-82--import-minveo-statements)                     | ✅    | Import Minveo statements                     | [Securities](#securities)         |
| [US-83](#us-83--generic-payees)                               | ✅    | Generic payees                               | [Categorizing](#categorizing)     |
| [US-84](#us-84--recognize-ing-dibas-documents)                | ✅    | Recognize ING Diba's documents               | [Statements](#statements)         |
| [US-85](#us-85--recognize-minveos-documents)                  | ✅    | Recognize Minveo's documents                 | [Statements](#statements)         |
| [US-86](#us-86--recognize-dkbs-credit-card-statements)        | 🚫    | Recognize DKB's credit card statements       | [Statements](#statements)         |
| [US-87](#us-87--recognize-hypovereinsbanks-documents)         | ✅    | Recognize HypoVereinsbank's documents        | [Statements](#statements)         |
| [US-88](#us-88--recognize-1822direkts-documents)              | ✅    | Recognize 1822direkt's documents             | [Statements](#statements)         |
| [US-89](#us-89--recognize-the-documents-of-the-small-senders) | ✅    | Recognize the documents of the small senders | [Statements](#statements)         |
| [US-90](#us-90--file-several-documents-at-once)               | ✅    | File several documents at once               | [Statements](#statements)         |
| [US-91](#us-91--upload-a-zip-of-documents)                    | ✅    | Upload a zip of documents                    | [Statements](#statements)         |
| [US-92](#us-92--propose-a-new-account-from-a-statement)       | ✅    | Propose a new account from a statement       | [Statements](#statements)         |
| [US-93](#us-93--import-ing-dibas-depot-notices)               | ✅    | Import ING DiBa's depot notices              | [Securities](#securities)         |
| [US-94](#us-94--import-dnbs-fund-statements)                  | ✅    | Import DNB's fund statements                 | [Securities](#securities)         |

### Maintaining this file

- A new story takes the next free ID — one above the highest in the table — and goes under the area it is about, in ID order, as `### US-N — Title`. It also gets a row in the table above.
- When a story's state changes, update the state icon both in the story and in the table.
- A story keeps its title once given: the table links to the story by its heading.
- A story whose criteria are not yet worked out carries **Notes** instead of **Acceptance criteria**; the label changes when the story is refined.
- Marking a story done changes only its state icon; it leaves the Scheduling table with it.
- Principles that apply across stories go into ADRs in [adr/](adr/), not into stories.

## Platform

### US-1 — Deploy the app to Fly.io

**Done ✅** — As the owner, I want an empty app running on Fly.io that stops when idle and starts on the next request, so hosting costs about €1–2 a month.

**Acceptance criteria:**
- The app answers over HTTPS on its Fly.io address; plain HTTP redirects to HTTPS.
- After a few minutes without requests the machine is stopped; the next request starts it and gets an answer.
- The ledger and documents live on a persistent volume that survives a redeploy.

**Decisions:** US-1 → [ADR-0007](adr/0007-fly-io-stop-when-idle-sqlite.md)

### US-2 — Log in with a password

**Done ✅** — As the owner, I want to log in with one password, so nobody else can open my finances.

**Acceptance criteria:**
- Without a valid session every page and API call is refused and the login screen is shown.
- The right password starts a session; a wrong one is refused without saying more.

### US-3 — Second factor with TOTP

**Done ✅** — As the owner, I want to confirm a login with a code from my authenticator app, so a stolen password alone is not enough.

**Acceptance criteria:**
- TOTP is set up once by scanning a QR code shown by the app and confirming one code.
- Once set up, a login needs the password and a valid current code.

**Decisions:** US-3 → [ADR-0002](adr/0002-ledger-lives-on-the-server.md)

### US-4 — Recovery codes

**Done ✅** — As the owner, I want a few one-time recovery codes, so I can still log in when my phone is lost.

**Acceptance criteria:**
- Recovery codes are shown once when TOTP is set up.
- Each code replaces the TOTP code for exactly one login, then stops working.

### US-5 — Stay logged in per device

**Done ✅** — As the owner, I want to stay logged in on a device for 30 days, so I don't type the code on every visit.

**Acceptance criteria:**
- A session on one device lasts 30 days without asking again.
- One action ends all sessions on all devices.

### US-6 — Use the app on the phone

**Done ✅** — As the owner, I want to use the app in the phone's browser and add it to the home screen, so I can do everything from the phone, with less comfort accepted.

**Acceptance criteria:**
- Every screen is usable at phone width without horizontal scrolling.
- The app can be added to the home screen and opens without browser bars.

**Decisions:** US-6 → [ADR-0006](adr/0006-dioxus-spa.md)

### US-7 — Switch between German and Norwegian

**Done ✅** — As the owner, I want to switch the app's language between German and Norwegian at any time, so I can use either of my languages.

**Acceptance criteria:**
- All texts of the app exist in German and Norwegian; there is no English in the app.
- Switching takes effect at once and is remembered.
- Dates and numbers follow the chosen language; bank texts are never translated.

### US-8 — Backup endpoint

**Done ✅** — As the owner, I want an endpoint that delivers a complete, consistent backup, so the data can be restored after any loss.

**Acceptance criteria:**
- The endpoint is reachable only with a valid login or the API key.
- It delivers a consistent snapshot of the ledger and all statements and bank documents. Changes made while a backup is pulled may be missing from it, as long as the ledger is consistent: the next backup has them.
- The API key is made on a settings screen, shown only once, and making a new one ends the old one; the screen says when the current key was made.
- The API key opens the backup.

**Notes:** The endpoint has no page of its own: its only user is the backup binary (US-10). The login needs a code from the phone, which a program run from cron cannot type, hence the API key, usable later for other automation too (owner, 2026-12-18).

**Decisions:** US-8 → [ADR-0005](adr/0005-backups-pulled-by-a-notebook-binary.md)

### US-9 — Open-format export in the backup

**Done ✅** — As the owner, I want the backup to contain an export of the ledger in an open format, so my data stays readable without the app.

**Acceptance criteria:** checked by an automated test that runs beancount's own check on a file made from dummy data.
- The backup contains the ledger as one beancount file that beancount's own check accepts without errors.
- It holds every account and every transaction with its payee and its category or split. A transfer is one transaction; one between currencies carries both amounts as on the statements, and no amount is converted at a rate the statements don't show.
- A transaction not yet categorized is booked to one account for the uncategorized, so the file always balances.
- The closing balance of every reconciled statement is a balance assertion on its account.
- All account names are German, the root accounts included. Names that beancount does not accept are converted the same way every time, and no two names end up the same.
- Every statement and bank document is attached to its account on its date, by a path relative to the beancount file, so fava opens it from the backup folder. A bank document that belongs to no account goes on the bank's main account.

**Notes:** The snapshot (US-8) is what a restore uses; the beancount file is the view without the app, opened with fava, so it need not hold what only the app knows, such as review state or which decisions were automatic. Securities appear only as money paid and received; holdings follow in US-69. Moved to the end of step 2, since the app is not used for real before then (owner, 2026-12-18). A beancount transaction has one date: a transfer whose legs are booked on different days is two entries, one on each day, through an account for money in transit and tied by a link, so every balance assertion holds; an open transfer waits in that account too. The app's categories do not say income or spending: a top category goes with everything under it under income when most of its parts bring money in, otherwise under spending (owner, 2026-12-23). Confirmed by the owner after building it (owner, 2026-12-23): a category the app only proposes counts as not categorized. A bank document of no account goes on the bank itself, the account above the bank's accounts, among the debts if all of them are loans. A statement after a flagged one of its account has no assertion, as the ledger misses its balance from the flagged one on; a difference the owner accepted is booked against an equity account where it arises, so the assertions after it hold. Money paid for securities goes to the depot, and an opening balance or what moves only in a depot goes against equity.

**Decisions:** US-9 → [ADR-0005](adr/0005-backups-pulled-by-a-notebook-binary.md)

### US-10 — Backup binary on the notebook

**Done ✅** — As the owner, I want a command-line program on my notebook that pulls the backup into a configured folder, so borg can back it up, by hand or from cron.

**Acceptance criteria:**
- One command pulls the whole backup (the ledger's snapshot, the beancount file and the statement archive) into the configured folder. The app's address, the API key and the folder come from a configuration file.
- Afterwards the folder holds exactly the latest backup: a document removed in the app is gone from it too. borg keeps the older states.
- The new backup replaces the previous one only once it has arrived complete. A failed or incomplete run leaves the previous one untouched, says what failed and ends with an error status, so cron reports it; a successful run prints nothing.
- A document already in the previous backup with the same path and size is not downloaded again.
- After a successful run the binary tells the app, which records the moment as the last backup (US-12); a failed run tells it nothing.
- A documented restore procedure brings the app back from the backup folder onto a fresh Fly volume. An automated test restores a pulled backup into an empty data directory and checks that the app serves the same ledger and documents.
- The owner has followed the restore procedure once into a fresh Fly app and found the same ledger, documents and login there.

**Notes:** Moved to the end of step 2 with US-9 (owner, 2026-12-18).

**Decisions:** US-10 → [ADR-0005](adr/0005-backups-pulled-by-a-notebook-binary.md)

### US-11 — Things to do

**Done ✅** — As the owner, I want what most likely needs doing shown as notifications inside the app, so the app never has to notify me outside it.

**Acceptance criteria:**
- Every screen's header has a notifications icon with the number of lines due; with none due it shows no number and is greyed out.
- Tapping it opens a panel with one line per kind of task, each with a count (or, for the backup, an age) and a link to the screen where it gets done, in a fixed order. A kind with nothing to do has no line; with nothing to do at all, the panel says so in one sentence.
- Every line can be dismissed and is then no longer counted. It then stays away on every device until the app has been idle and stopped; on the next use it is back if still due. A dismissed line stays away for the rest of that use even if its count changes. Dismissing the last line closes the panel.

**Notes:** The kinds come from other stories: an overdue backup (US-12), statements not imported (US-23), missing statements (US-30), statements to read again (US-28), unreconciled statements (US-34), transactions to review (US-40), open transfers (US-48). The first version has only the backup's line. Dismissing is held only while the app runs, so nothing about it is stored. Notifications rather than a list on the start screen, which is the overview of US-70 (owner, 2026-12-18). The icon greyed out with nothing due, so it does not look too important, and the panel closing after the last line is dismissed (owner, 2026-12-19).

The notifications icon goes into the header that the overview (US-70) brings with the single-page app.

**Decisions:** US-11 → [ADR-0007](adr/0007-fly-io-stop-when-idle-sqlite.md)

### US-12 — Remind of an overdue backup

**Done ✅** — As the owner, I want a reminder among the things to do when the last pulled backup is too old, so I don't forget it.

**Acceptance criteria:**
- The backup binary can confirm a complete backup to the app with the API key, as it pulls the backup; the app records the moment.
- The settings screen shows, next to the API key, when the last backup was confirmed, or that there has been none yet.
- When the last confirmed backup is more than 90 days old, or there has been none, the things to do have a line saying how long ago it was, leading to the settings screen.

**Notes:** The settings screen moves into the single-page app with this story. The app's side of the confirmation is built here, so the reminder works before the binary exists; the binary calls it in US-10. Stays in step 1 while the backup binary comes at the end of step 2: until the first backup is pulled, the reminder is always due. Threshold 90 days (owner, 2026-12-18).

### US-66 — Log in with a passkey

**Backlog ⏳** — As the owner, I want to log in with a passkey, so logging in is easier and still safe.

### US-72 — Menu in the header

**Done ✅** — As the owner, I want a menu button in the header, so the header stays uncluttered, above all on the phone.

**Acceptance criteria:**
- The header shows a menu button (☰) to the left of MyMoney.
- The menu holds the link to the settings and the language switch; neither shows in the header itself any more.
- The menu opens and closes with a tap or click, and closes when one of its entries is chosen.

**Notes:** Asked for after US-70 (owner, 2026-12-18).

### US-77 — Reload into a new deployment

**Done ✅** — As the owner, I want to be told when the app open on my screen is older than the one deployed, so a tab or the app on the phone's home screen doesn't keep running an old version after a deploy.

**Acceptance criteria:**
- The settings screen shows the version of the app in the browser: its commit, short, and the commit's date.
- When the server runs a different version than the app in the browser, the things to do have a line saying that a new version is there; tapping it reloads the app, which then runs the server's version.
- An app opened before a deploy shows the line at the latest when it next asks the server for the things to do.

**Notes:** Asked for together with US-78 (owner, 2026-12-19). A reload is enough: the app is fetched from the server again, nothing caches it. Builds on the things to do (US-11) and the settings screen in the single-page app (US-12).

### US-78 — Remind of commits not deployed

**Done ✅** — As the owner, I want to see whether the deployed version is behind the default branch on GitHub, so I don't forget to deploy what I have pushed.

**Acceptance criteria:**
- The settings screen shows the deployed version (its commit, short, and the commit's date) and how it compares to the default branch on GitHub: the same, newer, or behind by how many commits. When GitHub can't be asked, it says so instead.
- When the default branch has commits the deployed version lacks, the things to do have a line saying how many, leading to the settings screen. A deployed version that is the same as the default branch or newer than it gives no line, nor does a failed comparison.
- A version deployed from a commit that is not on the default branch counts as behind by the commits of the default branch it lacks.

**Notes:** Asked for after US-75 (owner, 2026-12-19). Deploying stays manual from the notebook, not from GitHub Actions, at least for now (owner, 2026-12-19). The repository is public, so GitHub is asked without a token (owner, 2026-12-19); its limit of 60 requests an hour per address is why the answer is kept while the app runs rather than fetched on every screen. A reload does not help here, only a deploy. Builds on the things to do (US-11) and the settings screen in the single-page app (US-12).

## History

### US-13 — Convert KMyMoney accounts and transactions

**Done ✅** — As the owner, I want my accounts, transactions and securities from KMyMoney up to 31.12.2024 in the ledger, so my history since 2005 is not lost.

**Acceptance criteria:** checked automatically on every run; the owner never checks the result by hand.
- One command on the notebook reads the KMyMoney file and sends the converted history to the app with the API key. Every run replaces all data in the app.
- All accounts are taken over with their currency, bank and whether they are closed; all transactions up to 31.12.2024 with date, amount, payee, memo as statement text, splits and categories (US-15). A transaction between two of the owner's accounts becomes a transfer, also between currencies. Transactions after 31.12.2024 are not taken over.
- Securities are taken over with their trades, dividends and prices up to 31.12.2024; they are kept without screens until step 4.
- Before replacing anything, the app checks the converted history against figures the command computes from the KMyMoney file on its own: every account's balance at every month end, every security's units at every month end, and every category's total per year. On any difference nothing is replaced; the command names the account, security or category and the month or year, and ends with an error status.

**Notes:** Real data stays local (Privacy in finance.md): the command runs on the notebook and only the converted history leaves it, for the app. A one-time action, so it gets no screen. The conversion stays until the owner, satisfied with its results and with the app fully working, removes it in a story of its own; no other story removes it (owner, 2026-12-23). Securities are converted here rather than in step 4 because the conversion runs only once (owner, 2026-12-18). Depots: ADIG (closed 2006), DiBa, UniProfiRente, DNB aksjesparekonto; funds in EUR, USD and NOK; Bouvet.

### US-14 — Categories in German and Norwegian

**Done ✅** — As the owner, I want one set of categories, each with a German and a Norwegian name, so categories work the same for all currencies.

**Acceptance criteria:**
- Every category has a German and a Norwegian name; both are required.
- Categories can be nested one level (category and subcategory).

**Notes:** The first set comes from the mapping file of US-15 through the conversion; screens to change it follow in US-43 (owner, 2026-12-18). Nesting is lifted to any depth by US-43 (owner, 2026-12-20).

### US-15 — Map KMyMoney's categories

**Done ✅** — As the owner, I want to map each KMyMoney category onto the new set in one file the conversion drafts for me, so the German and Norwegian duplicate trees become one.

**Acceptance criteria:**
- The conversion's command drafts a mapping file from the KMyMoney file: every category used by a transaction, with a proposed new category (German name, Norwegian name, parent). It pairs the German and Norwegian trees where it can and marks what it could not pair.
- The command refuses to convert while a category used by a converted transaction has no mapping, and lists those categories.
- Every KMyMoney category used by a converted transaction is mapped to exactly one new category, and converted transactions carry it.
- To change the mapping, the owner changes the file and converts again, until the app is used for real; from then on categories change only in the app (US-43).

**Notes:** A file rather than a screen: the mapping is done once, before real use. The draft is made on the notebook, so the KMyMoney file never leaves it (owner, 2026-12-18).

**Notes:** 179 categories in KMyMoney, 79 used since 2022, in a German and a Norwegian tree.

### US-16 — Browse accounts and transactions

**Done ✅** — As the owner, I want to see each account's transactions and look things up in them, so I can look at my history.

**Acceptance criteria:**
- Each account in the overview (US-70) leads to its transactions: one list, newest first, that loads more as it is scrolled.
- A month or a year can be chosen, and the list jumps there.
- A search within the account finds transactions by payee, statement text or amount and lists only those, each still with the account's running balance at that transaction.
- Each transaction shows date, payee, amount, category and running balance; at phone width in two lines. A split shows the number of its parts instead of a category; a transfer shows the other account and leads to the same transfer there.
- Tapping a transaction opens its details: the statement text, the splits with their categories and amounts, and for a transfer between currencies both amounts.

**Notes:** The list of accounts with their balances moved to the overview, US-70. Searching all accounts at once is US-71. Changing a category from the details comes with US-41 (owner, 2026-12-18).

### US-73 — Expand only transactions with details

**Done ✅** — As the owner, I want only transactions that have more to show to open on a tap, with a sign that they can, so I don't tap a transaction for nothing.

**Acceptance criteria:**
- A transaction opens on a tap only if its details show something its line does not already show: a statement text that differs from the payee, the parts of a split, or the other amount of a transfer between currencies.
- A transaction that opens carries a sign that it can; the others carry none and do nothing on a tap.
- Where the line itself shows more (US-74), fewer transactions open.

**Notes:** Asked for after US-16: for many transactions the details repeat what the line shows (owner, 2026-12-18).

### US-74 — Wider transaction rows on the desktop

**Done ✅** — As the owner, I want the transaction list to use the width of the desktop screen, so I see more of each transaction without opening it.

**Acceptance criteria:**
- On a screen wider than a phone, each transaction's line also shows its statement text, unless it is the same as the payee, and for a split the categories of its parts instead of their number.
- On the desktop, a transaction then opens only for what its line still leaves out (US-73), such as the other amount of a transfer between currencies.
- At phone width the line stays as it is.

**Notes:** Asked for after US-16 (owner, 2026-12-18).

## Statements

### US-17 — Upload statements in a batch

**Done ✅** — As the owner, I want to upload many PDFs at once from desktop or phone, so importing several months is one step.

**Acceptance criteria:**
- The menu leads to an upload screen, where several PDFs are chosen at once: on the desktop from the file dialog, on the phone from its file picker.
- Every file of a batch gets its own result line: filed, with bank, account and period (US-18); already there, naming the document already in the archive; or refused, with the reason (not a PDF, not recognized, no account with that number).
- A file that fails does not stop the others in the batch. A refused file leaves nothing behind.
- As soon as new files are being chosen, the last batch's lines are gone; while a batch is under way, the screen shows that it is: how many files, how much of them is sent, and then that they are being filed.
- A batch of 50 statements goes through in one upload, on the desktop and on the phone.

**Notes:** No watched inbox folder in ownCloud. Built together with US-18, so no uploaded document is ever left unfiled (owner, 2026-12-19). On the phone the screen at first showed no sign of an upload under way and kept the last batch's lines, which confused (owner, 2026-12-19).

### US-18 — Recognize uploaded documents

**Done ✅** — As the owner, I want the app to recognize bank, account, period and type of each uploaded PDF, so I don't file anything by hand.

**Acceptance criteria:** checked by automated tests on samples made from the owner's real statements, with names, addresses, account numbers and amounts replaced; the samples go into the repo, the real statements never do.
- The app recognizes statements of DNB current accounts, DNB savings accounts (labelled Sparekonto, Sparekonto Pluss or Fastrenteinnskudd), N26, and DKB in both its layouts (before and from October 2023): the bank, the account number or IBAN, the period, and that the document is a statement. There is at least one sample for each of these, and one of a first statement, which names no previous balance.
- Each account in the ledger has its account number and its IBAN, as far as KMyMoney has them, which the conversion takes from there; the account's page shows both, or that it has neither. A recognized statement is filed in the statement archive under the account with its number: spaces and dots don't count, and an IBAN matches the account number it contains.
- A statement whose number belongs to no account is refused, naming the bank and the number. Any other PDF is refused as not recognized, until US-19.
- A PDF that is byte for byte a document already in the archive, or a statement of the same account and period as one already there, is reported as already there and not stored again; the archive keeps the first one. A statement of the same account with another period is filed as a statement of its own, even with the same statement number.
- Statements from before 2025 are recognized and filed the same way; they are only filed, never imported (importing is US-23–US-26).
- Converting again (US-13) keeps the archive: every filed statement is afterwards under the account with its number.
- Run locally over every statement of these kinds in the owner's folder of real documents, recognition files each one, under the right account, with nothing refused; the result is not kept in the repo.

**Notes:** Only these four kinds of statement first; documents of all other banks follow in US-79 (owner, 2026-12-19). Matching by number, because DNB already holds several accounts of the owner's; the owner adds the missing numbers (DKB-Cash, N26) in KMyMoney and converts again (owner, 2026-12-19). Two DNB savings accounts are missing in KMyMoney, a Fastrenteinnskudd closed in 2024 and a Sparekonto Pluss still in use in 2025; the owner adds them there, with the transfers in and out, and converts again, since the history up to 31.12.2024 comes only from KMyMoney (owner, 2026-12-19). DKB issued statement 6/2023 twice, in the old layout and again in the new one with a longer period; both are kept, and the overlap is for the continuity check (US-32). Both number and IBAN shown, where an account has both (owner, 2026-12-19).

### US-19 — Ask when recognition fails

**Done ✅** — As the owner, I want to be asked only about documents the app cannot recognize, so nothing is filed wrong silently.

**Acceptance criteria:**
- A document the app cannot recognize is no longer refused on upload (US-18): it is kept whole, its result line says "to file", and it goes into a list of documents to file. So does a recognized statement whose number belongs to no account, with its bank, number and period already filled in.
- The things to do have a line with the number of documents to file, leading to the list.
- From the list, each document opens as a PDF and is filed by choosing its bank (one of the ledger's, or a new one), its account or none, its type (statement or bank document), and its date or, for a statement, its period. It is then in the archive (US-20) and no longer in the list.
- A document filed by hand is only filed, never imported.
- A statement whose number belongs to no account is filed either under an existing account, which then takes the statement's number so that its next statement matches by itself, or under a new account made right there: the owner gives its name; bank, currency and number come from the statement, and it starts at the opening balance of its first statement. A new account's statements are then imported like those of any account.
- A document in the list can be deleted, for one uploaded by mistake.
- The rule for what is already there (US-18) also covers the documents in the list.
- Converting again (US-13) puts a document filed by hand under an account the conversion no longer has back into the list.

**Notes:** Until this story, a document the app cannot recognize, or a statement of an account the ledger doesn't know, is refused on upload (US-18) (owner, 2026-12-19). Kept and asked about later rather than asked during the upload, since a batch from the old banks would otherwise mean many questions at once, awkward on the phone (owner, 2026-12-19). Creating accounts belongs here: an account opened after the cutover, such as another fixed-term account, first shows up with its statement, and no other story makes accounts (owner, 2026-12-19).

### US-20 — Statement archive

**Done ✅** — As the owner, I want every uploaded statement kept and filed by bank, account and period, and openable as PDF, so I no longer keep my own archive.

**Acceptance criteria:**
- The menu leads to the statement archive, grouped by bank and then by account, closed accounts included. Bank documents that concern no account are under their bank.
- Each account's documents are listed newest first, each with its type and its period (statement) or date (bank document).
- Tapping a document opens it as a PDF in the browser, on the desktop and on the phone, together with how it is filed and whether the app recognized it or the owner filed it.
- Each account's page leads to its documents in the archive.

**Notes:** Replaces the folder hierarchy in ownCloud. A document appears in the archive only whole, never half written: the backup fetches each document once and would keep a cut-short one for good (US-8, 2026-12-18). Grouped by bank and account; no search or filters for now, which about 1,800 documents don't need yet (owner, 2026-12-19).

### US-21 — File bank documents

**Done ✅** — As the owner, I want other documents from my banks stored and filed by bank and account, without being read, so all my finance documents are in one place.

**Acceptance criteria:** checked by automated tests on samples made from the owner's real documents, with names, addresses, account numbers and amounts replaced, at least one per type; the real documents never go into the repo.
- Bank documents of DNB, N26 and DKB are recognized on upload: the bank, the account if the document names one, the date, and a type such as annual tax summary, depot report, change of terms or letter, as found in the owner's folder. What they say is not read.
- A recognized bank document is filed under the account with its number, or under its bank if it names no account.
- A bank document of these banks that is not recognized goes into the list of documents to file (US-19).
- The rule for what is already there (US-18) applies as for statements.
- Run locally over the owner's folder of real documents, the bank documents of these banks are listed as recognized, with their filing, or as left to file; the owner looks through the list and finds nothing filed wrong.

**Notes:** Reshaped to the bank documents of the banks whose statements US-18 recognizes; those of all other banks follow in US-79 (owner, 2026-12-19). DKB's credit card statements are statements of the card account, not bank documents; they come with US-79. The types, as found in the owner's folder: tax summary, fee statement, depot report, transaction notice, interest change, change of terms, terms and conditions, letter (owner, 2026-12-20). A recognized bank document naming an account that no account of the ledger has goes into the list of documents to file, like a statement (owner, 2026-12-20). Only the same bytes count as already there for a bank document: two documents of one bank, account, type and day may differ, and the same one in German and English is kept twice (owner, 2026-12-20).

### US-22 — Refile a document

**Done ✅** — As the owner, I want to correct a document's recognized bank, account, period or type, so a wrong recognition can be fixed.

**Acceptance criteria:**
- Opened in the archive, a document filed by hand (US-19) or a recognized bank document (US-21) can be refiled with the form used for filing, filled in with its current filing, or sent back to the list of documents to file.
- A statement the app recognized cannot be refiled; the archive says that the app read its filing from the document.
- An account's number can be corrected on its page. Statements the app recognized then follow their numbers; one whose number belongs to no account any more goes into the list of documents to file.
- Refiling never changes the document itself, only where it is filed; the next backup has it at its new place and no longer at the old one.

**Notes:** A statement the app read wrongly is fixed by fixing its recognizer and reading it again (US-28), as for facts, rather than by hand (owner, 2026-12-19).

### US-23 — Import DNB current account statements

**Done ✅** — As the owner, I want transactions imported from DNB current account statements, so I no longer type them in.

**Acceptance criteria:** checked by automated tests on samples made from the owner's real statements, with names, addresses, account numbers and amounts replaced, covering every kind of line found in the owner's statements (card payment, Vipps, transfer, salary, interest, fees); the real statements never go into the repo. The first six criteria hold for every importer (US-23–US-26).
- A recognized statement whose period ends on 1.1.2025 or later is imported as soon as it is filed, in the same upload; its result line says how many transactions it added. Statements already in the archive when the importer ships are read once from the archive. Statements ending before 1.1.2025, and statements filed by hand (US-19), are only filed.
- Each transaction gets every date the statement prints for it: the booking date, and where there is one the date of use and the value date. The transaction list shows the booking date; the transaction's details show the others where present.
- The statement text is the transaction's whole description exactly as printed, every line in order. In addition, what the importer picks out reliably is kept as details of its own and shown in the transaction's details where present: the other party's IBAN and BIC, the reference, the original amount and currency, the exchange rate, the card fee and the bank's archive reference.
- The statement keeps its number, its opening and closing balance, and which version of its importer read it (US-28).
- A statement the importer cannot read in full (a layout it does not know, a line it does not understand) stays filed, but nothing of it is imported. Its result line says "filed, not imported" with the reason; the things to do have a line with the number of statements not imported, leading to their list.
- From a statement whose period starts before 1.1.2025, only transactions booked on 1.1.2025 or later are imported; the earlier ones are already in the history from KMyMoney.
- DNB current account statements are imported: the columns "Ut av konto" and "Inn på konto", the date of use ("Bruk"), booking date ("Bokføring") and value date ("Rentedato"), and descriptions over several lines.
- Run locally over every DNB current account statement from 2025 on in the owner's folder, each one is imported, and its opening balance plus its transactions gives its closing balance; the result is not kept in the repo.

**Notes:** Columns "Ut av konto" / "Inn på konto"; pdftotext works on them (finance.md). Imported on filing rather than by a step of its own (owner, 2026-12-20). All dates imported, in case they prove useful later; only the booking date in the list, since it always falls in the statement's period and keeps the balances per statement (owner, 2026-12-20). A statement read only in part is not imported at all, so no half-read statement is in the ledger; it is read again once its importer is fixed (US-28) (owner, 2026-12-20). The statements straddling the cutover give a correct balance with the history (owner, 2026-12-20). The statements of the DNB ASK's money account (1260.45.16860), labelled Aksjesparekonto until February 2025 and Brukskonto from March 2025, are imported as a current account's too (owner, 2026-12-20).

### US-24 — Import DNB savings account statements

**Done ✅** — As the owner, I want transactions imported from DNB savings account statements, so savings are in the ledger without typing.

**Acceptance criteria:** checked by automated tests on samples as in US-23, at least one each of Sparekonto, Sparekonto Pluss and Fastrenteinnskudd, and one with interest credited.
- Statements of DNB savings accounts are imported as in US-23, whatever period they cover.
- Run locally over every DNB savings account statement from 2025 on in the owner's folder, each one is imported, and its opening balance plus its transactions gives its closing balance.

**Notes:** Statements cover longer periods.

### US-25 — Import N26 statements

**Done ✅** — As the owner, I want transactions imported from N26 statements, so my EUR account needs no typing.

**Acceptance criteria:** checked by automated tests on samples as in US-23, covering every kind of line found in the owner's N26 statements (card payment, direct debit, incoming and outgoing transfer).
- N26 statements are imported as in US-23: the booking date ("Verbuchungsdatum") and value date ("Wertstellung"); the other party, its IBAN and BIC, the kind of transaction and the reference from descriptions over several lines.
- Run locally over every N26 statement from 2025 on in the owner's folder, each one is imported, and its opening balance plus its transactions gives its closing balance.

**Notes:** Descriptions span several lines (payee, IBAN, reference). As much as the statement prints is kept as details of its own, so nothing is lost: the other party, the kind of transaction and, for a card payment, the bank's category too, besides IBAN, BIC and reference (owner, 2026-12-20). The value date's line is left out of the statement text; a line with no IBAN above it is not taken as a reference (owner, 2026-12-20).

### US-26 — Import DKB statements

**Done ✅** — As the owner, I want transactions imported from DKB statements, so the account I use between Germany and Norway needs no typing.

**Acceptance criteria:** checked by automated tests on samples as in US-23, in both layouts (before and from October 2023), including a card payment in another currency and a statement that starts in 2024 and ends in 2025.
- DKB statements are imported as in US-23, in both layouts: for a card payment in another currency, the original amount and currency, the exchange rate and the card fee are kept as details.
- Run locally over every DKB statement from 2025 on in the owner's folder, each one is imported, and its opening balance plus its transactions gives its closing balance.

**Notes:** The old layout is read too, though its statements are before the cutover: the check against KMyMoney (US-29) reads them.

### US-27 — Import a statement only once

**Done ✅** — As the owner, I want uploading the same statement again to change nothing, so batches can overlap safely.

**Acceptance criteria:**
- Uploading a batch that was uploaded before changes nothing in the ledger: each of its statements is already there (US-18).
- A statement issued later than one already imported of the same account, whose period covers that one's whole period, replaces it: the older one's transactions leave the ledger and the newer one's are imported. Interpretations stay on every transaction still there (same booking date, amount and statement text). Which one is newer goes by the date printed on it, not by the order of upload.
- The replaced statement stays in the archive, marked "replaced by" the newer one, which it links to; the continuity check (US-32) skips it. A statement uploaded after the one that replaces it is filed as replaced and not imported.
- A statement whose period overlaps an imported one's only in part is filed but not imported, with the reason "overlaps statement …", among the statements not imported (US-23).

**Notes:** A later statement covering an earlier one is taken as its correction, as DKB did with statement 6/2023 (US-18). A partial overlap is not resolved: until one occurs, it is not worth guessing which statement holds which transaction (owner, 2026-12-20). A statement its importer cannot read in full neither replaces another nor keeps one out of the ledger until it is read (2026-12-20). Showing a transaction that is gone while carrying an interpretation moved to US-41, as until then no interpretation can be set on an imported transaction (owner, 2026-12-20).

### US-28 — Re-import after an importer fix

**Done ✅** — As the owner, I want to import a statement again after its importer was fixed, keeping my categories and other interpretations, so mistakes in facts can be corrected.

**Acceptance criteria:**
- After a deploy that changed the recognizer or the importer that read some statements, the things to do have a line on the next use, such as "N26 importer improved: 43 statements to read again". The statements not imported (US-23) are among them once their importer changed.
- One tap reads them all again from the archive. The result lists the statements that changed, with what changed: a transaction added or gone, an amount, date, text or period changed, a statement now imported or no longer. Statements that did not change leave the list silently.
- The facts become what the statement now says. Interpretations stay on every transaction still there; one that is gone while carrying an interpretation is shown with it.
- Reading again covers recognition too: a statement now recognized with another period or account moves there by itself (US-22).

**Notes:** How it works (owner, 2026-12-19): the app records which version of its recognizer and importer read each statement. After a deploy that changed one of them, the things to do have a line on the next use. One tap reads them all again from the archive. A transaction whose date, amount or text the fixed importer reads otherwise, in the same place in the statement, is still there, corrected, keeping what the owner set (2026-12-20). Not read again: a document in the list to file that the recognizer did not recognize at all, and a recognized bank document, which the owner can refile by hand (2026-12-20). The screen is reached from the line of the things to do only, not from the menu (owner, 2026-12-20).

**Decisions:** US-28 → [ADR-0008](adr/0008-facts-come-only-from-statements.md)

### US-29 — Check the importers against KMyMoney

**Done ✅** — As the owner, I want the transactions imported from the January–March 2025 statements compared with KMyMoney, so I can trust the importers before retiring KMyMoney.

**Acceptance criteria:** the owner runs the check and looks through its result; nothing of it is kept in the repo.
- One command on the notebook reads the KMyMoney file and every DNB, N26 and DKB statement in the owner's folder, of any year, and compares them per account: transactions are paired by booking date and amount. It lists, by account and year, the transactions only on one side and the month ends where the balances differ.
- What is left pairs up as well where KMyMoney dates it otherwise: the same amount up to 7 days apart, the nearest first; and one statement line against two or three KMyMoney transactions of one day up to 7 days apart that add up to it, as DKB's quarterly interest, which KMyMoney splits into debit and credit interest. Such pairs are counted by account, not listed, and a KMyMoney transaction paired so counts on the statement's day in the balances. Two KMyMoney transactions of one day on one account that cancel each other out, and pair with nothing, are left aside and counted.
- For the transactions of January–March 2025 that pair up, the command takes KMyMoney's category over into the app with the API key; such a category is marked as taken from KMyMoney, as automatic decisions are marked, and changed like any other.
- For every pair, of any year, the command also sends the statement text with KMyMoney's payee and category to the app, which learns from them (US-35, US-38, US-39); the history itself is not changed.
- A difference where KMyMoney is wrong is fixed in KMyMoney, followed by converting again (US-13); one where an importer is wrong is fixed in the importer. The app never corrects the history itself.
- Done when every difference is explained: for January–March 2025 by a fix, for the years before also as "KMyMoney is known to differ here, left as is".

**Notes:** KMyMoney was reconciled up to 31.03.2025. The statements before 2025 are compared too, though only filed in the app: in theory they match, and that gives more confidence in the importers (owner, 2026-12-20). KMyMoney's categories for January–March 2025 are taken over so that quarter is not categorized twice, a one-time exception to setting interpretations through the app's controls (owner, 2026-12-20). Only the days the statements in the folder cover are compared, up to 31.03.2025; a statement replaced by a later issued one is left out (US-27). A category the owner set is never replaced by KMyMoney's; one taken over before is replaced by the next run. Converting again drops what was taken over and the pairs: the check is run again after it (2026-12-20). The comparison is one of the local checks on the notebook, which send nothing; sending the pairs is a command of its own, so a check can be run as often as needed (2026-12-21). On the real data, the transactions on one side only were nearly all KMyMoney dating a transaction otherwise than the bank books it: a transfer by the other account's day, the DKB Visa settlement by the card statement's, a fund purchase by its trade date; pairing them as well leaves the check usable to run again after a change to an importer. Everything else was explained; what KMyMoney lacks from March 2025 on the DNB share savings account does not matter, as the importers take over from 1 January 2025 (owner, 2026-12-21).

**Decisions:** US-29 → [ADR-0008](adr/0008-facts-come-only-from-statements.md)

### US-30 — Show missing statements

**Done ✅** — As the owner, I want the things to do to list statements I most likely have not uploaded yet, so gaps are noticed.

**Acceptance criteria:**
- A gap: between two statements of an account lies time that no statement covers, or a statement number is skipped. It is listed with the account and the period or number missing.
- An overdue statement: for an open account, the last statement ended longer ago than the account's usual interval between statements, plus two weeks. An account with a single statement counts as monthly.
- Only gaps and overdue statements from 1.1.2025 on count.
- The things to do have a line with the number of statements probably missing, leading to their list.

**Notes:** Each account's rhythm comes from its own statements, rather than being set per account: DNB current accounts and N26 are monthly, DKB irregular, savings accounts longer (owner, 2026-12-20).

### US-63 — Check old statements against KMyMoney

**Done ✅** — As the owner, I want every statement from before the cutover checked transaction by transaction against KMyMoney, so I can fix the history in KMyMoney while it is still converted.

**Acceptance criteria:** checked by automated tests on samples made from the owner's real statements, with names, addresses, account numbers and amounts replaced; the real documents never go into the repo.
- `check kmymoney` (US-29) covers the statements of every bank the app recognizes (US-18, US-79), active or not: besides DNB, N26 and DKB, those of ING Diba, HypoVereinsbank, 1822direkt, BHW, Bank of Scotland, ATB, Wüstenrot and Postbank. It needs neither the app nor the API key, and nothing of its result is kept.
- Each such statement is read in full: its opening and closing balance and every transaction, with its booking date, amount and text. One that does not add up, opening balance plus its transactions to its closing balance (as in US-31), or that cannot be read in full, is named as not compared, with the reason.
- Its transactions are compared with KMyMoney's on the account it is filed under, as US-29 compares them: paired by booking date and amount, then up to 7 days apart, then against two or three KMyMoney transactions of one day that add up; the transactions on one side only and the month ends where the balances differ are listed by account and year.
- Run locally over the owner's folder, every statement of these banks is read in full and compared; the result is not kept in the repo.

**Notes:** Less important; the history comes from KMyMoney. Moved into step 2, after US-31 and US-32, whose checks it reuses; their statements are recognized and filed by US-79 first (owner, 2026-12-19). Reshaped (owner, 2026-12-23): no longer an import into the app, but a check on the notebook of every pre-2025 statement, of the active banks too, against the KMyMoney file, which is where a difference is fixed, so a fix shows at once without converting. Transaction by transaction rather than only by balance, so the report names what is wrong. US-29's check already compares DNB's, N26's and DKB's statements of every year so; it is extended to the other banks, with its way of pairing, so there is one comparison and one report (owner, 2026-12-23). A local report only: no flags in the app, and no way to accept a difference; one that is left unfixed stays in the report. Fixing KMyMoney is the owner's own work after this story. Not covered: the depots' statements (step 4), Minveo's (US-82) and DKB's credit card statements (US-86, de-scoped). BHW's statements are read here too, which US-81 can reuse.

### US-64 — Check the årsoppgave

**Backlog ⏳** — As the owner, I want the annual tax summaries read and checked against the ledger, so differences are found before the tax return.

### US-79 — Recognize documents of all banks

**Done ✅** — As the owner, I want the documents of all my banks, current and past, recognized and filed in the app, so all my bank-related documents are in one place.

**Acceptance criteria:** what all senders share; each sender's documents are recognized by a story of its own (US-84 to US-89), checked as US-18 and US-21 are, on samples and by a run over the owner's folder.
- Besides DNB, N26 and DKB, the app recognizes the documents of every bank a sender's story adds, under the bank's name as the ledger has it from KMyMoney (ING Diba, HypoVereinsbank, Minveo, …).
- A statement of such a bank is read as in US-18: its bank, its account's number and IBAN, its period, its opening balance and the day it was issued. One that prints no IBAN, as older statements do, is filed by its number alone.
- A statement whose number belongs to no account goes into the list of documents to file (US-19), as in US-18. The owner adds the missing numbers in KMyMoney and converts again, as for DKB-Cash and N26.
- These statements are only filed, never imported, until a story brings their importer (US-81, US-82); those from before the cutover are checked against KMyMoney on the notebook (US-63).
- Bank documents of such a bank are recognized as in US-21, with the types found in the owner's folder; one that prints no date of its own is dated by the date in its file's name, as the bank's download names it ("Information_20161215.pdf") or as the owner named it ("2022-11-06 Selbstauskunft.pdf"); a tax summary is never dated so, as it belongs to the year it covers. A bank document the app does not recognize goes into the list of documents to file.
- The local checks (`check statements`, `check documents`) cover the folders of every sender whose story is done.

**Notes:** The owner's vision: every bank-related document in the app (owner, 2026-12-19). Split off from US-18, which recognizes only statements of DNB, N26 and DKB (owner, 2026-12-19). The owner's folder holds about 1,800 PDFs: by far most from ING Diba, Minveo, DKB, DNB, HypoVereinsbank and 1822direkt, then BHW, Union Investment, Bank of Scotland, ATB, Storebrand, Postbank and Wüstenrot; statements, credit card statements, annual tax summaries, depot reports and letters. Anything still unrecognized is filed by asking (US-19). The bank documents of DNB, N26 and DKB are US-21. Only filed here: checking old statements against the converted history is US-63. Tax papers and other documents not from a bank are not covered. Statements of the old banks are read as fully as in US-18, so US-63 imports them without reading anything new; one story per large sender, largest first, and one for the seven small senders together, with US-79 keeping what they share (owner, 2026-12-22). Done without Minveo's documents, which US-85 recognizes together with US-82 in step 4 (owner, 2026-12-23).

### US-84 — Recognize ING Diba's documents

**Done ✅** — As the owner, I want ING Diba's statements and documents recognized and filed, so my ING Diba archive is in the app.

**Acceptance criteria:** checked as US-18 and US-21 are: by automated tests on samples made from the owner's real documents, with names, addresses, account numbers and amounts replaced, at least one per kind; and by a run over the owner's ING Diba folder.
- Statements of the Girokonto and of the Extra-Konto are recognized (US-79): the period is the month (Girokonto) or the year (Extra-Konto) the statement is headed with, the opening balance its "Alter Saldo", the issue date its "Datum".
- The depot's documents are bank documents of the depot, by its Direkt-Depot number: trade settlements (buys, sells and their cancellations) and income settlements as transaction notices, annual depot statements as depot reports, cost statements as fee statements; each dated by its "Datum".
- Annual tax certificates and income summaries are tax summaries of the year they cover; the Girokonto's fee statements are fee statements; information, personal messages and other letters are letters, under the account they name if they name only one, else under the bank (US-21).
- `check statements` files every ING Diba statement under its account, Diba Giro and Diba Extra by the IBANs they have in KMyMoney, the depot's documents by the number the owner added to DiBa Depot there; `check documents` lists every other ING Diba PDF, and the owner looks through the list and finds nothing filed wrong.

**Notes:** 588 PDFs: 66 statements, 411 of the depot, the rest letters, tax papers and forms of the change of current account. The papers of the change of account and forms the owner filled in are left to file (owner, 2026-12-22). Decided while building it, and confirmed by the owner (2026-12-22): the last Girokonto statement, headed "Kontoauszug" alone, runs from its month's first day to its "Datum"; depot statements are dated by their "Datum", a few days after the day they show; ING Diba's notes about the electronic tax certificate are letters, not tax summaries; documents that name ING Diba only in passing, or print no date and have none in their name (the Girokonto's terms and conditions, a fund notice, the Bundesanzeiger copies), are left to file. The date in the file's name also dates ten documents of DNB and DKB that were left to file before (US-79), such as DNB's fund notices in the ASK folder and its customer agreements.

### US-85 — Recognize Minveo's documents

**Done ✅** — As the owner, I want Minveo's documents recognized and filed, so my Minveo archive is in the app.

**Acceptance criteria:** checked as US-18 and US-21 are: by automated tests on samples made from the owner's real documents, with names, addresses, account numbers and amounts replaced, at least one per kind, one of them in a zip (US-91); and by a run over the owner's Minveo folder, zips included.
- All of Minveo's documents are under the bank Minveo, as KMyMoney names it, whether DAB BNP Paribas or Minveo AG sent them.
- The monthly "Vermögensübersicht" is a statement of the depot's cash account (ADR-0013), by the IBAN of its Verrechnungskonto: its period is its month, its opening balance its "Saldovortrag", its issue date its "Erstellungsdatum". A statement whose accounts the ledger does not have proposes them (US-92): the cash account and, linked to it, the depot.
- A statement is filed under an account, a document of the depot under a depot: an IBAN never matches a depot, and a depot matches only by its depot number, spaces and dots not counting. So the IBAN of the Verrechnungskonto, which contains the depot's number, finds the cash account, and a trade notice finds the depot. The depots filed so far stay where they are.
- Bank documents of the depot, by its depot number: buy, sell, distribution and Vorabpauschale notices and the funds' notices (Avis-Gesellschaftshinweis) as transaction notices; the yearly depot statements, portfolio and performance overviews, year-end reports, "Abgeschlossene Geschäfte" and loss-threshold reports as depot reports; Minveo's fee invoices (Honorar) and the ex-post cost statements as fee statements; the yearly tax certificates, income summaries and Anlage SO as tax summaries of the year they cover; the letter about the US withholding tax, asking for the W-8BEN form, as a letter.
- The terms, price lists and advance information are terms, and letters and KYC notices are letters, under the bank. Forms the owner filled in and papers naming neither Minveo nor DAB, as the investment-guideline reports, are left to file; files that are not PDFs, failed downloads among them, are refused, as any such upload is.
- `check statements` files the 58 statements, July 2020 to May 2025 but for June 2021, a failed download, under the cash account, KMyMoney's "Minveo Depot" by the number its IBAN contains; `check documents` lists every other Minveo PDF, and nothing is filed wrong.

**Decisions:** US-85 → [ADR-0013](adr/0013-a-depots-money-is-an-account-of-its-own.md)

**Notes:** 316 PDFs: monthly "Vermögensübersicht" (the depot's statements, US-82), trade notices, Minveo's fee notices, portfolio overviews, annual reports and depot statements (owner, 2026-12-22). Done together with US-82, in step 4: KMyMoney holds only the owner's savings into Minveo, not its transactions, so the depot's documents are best recognized when its statements are imported (owner, 2026-12-23). Refined (owner, 2026-12-26): one bank for both senders, the account by the kind of document; the cash account and the depot share one number, so the kind of document decides whether an account or a depot is looked for. About 130 of the trade notices are only in two zips (US-91); some files in the folder of notices are failed downloads, not PDFs. Decided while building it, confirmed by the owner (2026-12-26): a statement's period is the days of its "Kontoübersicht vom … bis …", its month but for the first, from 08.07.2020, the day the account was opened; its depot is its "Konto/Depotnummer", printed even once the depot is empty; a depot's number matches with leading zeros not counting either, as DAB prints it with them on statements ("001234567006") and without on notices; a document of the depot is under the depot only, waiting in the list until the ledger has it, and so do the statements naming it, until the depot proposed for them is made; the local checks make that depot as proposed, as the owner would on the first statement, named after the cash account with the depot's number, as "Minveo Depot 001234567006", as KMyMoney's cash account is "Minveo Depot"; the documents of Minveo's portfolio number (the loss-threshold report) or customer number (the cost statements, tax papers, year-end letters, fee invoices) are under the bank; the year-end letters ("Jahresendreporting") are depot reports, the update of DAB's terms a change of terms, the letter about the US withholding tax a letter, as it asks for the W-8BEN form and covers no year; DAB's terms are dated by the month of their print code, Minveo's by their "Stand"; a PDF whose pages hold the comments of DAB's printing software is read past them, as the PDF reader stopped at them, which left the year-end letters, the loss-threshold report, the US tax letter and the 2022 tax certificate unread. Run over the owner's folder: 58 statements filed under Minveo Depot, as the one of June 2021 is a failed download; 264 notices and 19 reports under the depot, 47 documents under the bank; left to file the forms of DAB's, blank or filled in by the owner, the two investment-guideline reports, the 2020 report, the 2022 review and two explanations of the tax papers, which print nothing naming Minveo or DAB, a copy of the details' update whose name gives no date, and four PDFs the reader cannot read; the 33 failed downloads are refused as not PDFs, as any upload that is not one is. Nothing else in the owner's folders is filed otherwise than before. The criteria were changed to what was built: the US withholding tax letter, the failed downloads, the investment-guideline reports and the 58 statements (owner, 2026-12-26).

### US-86 — Recognize DKB's credit card statements

**De-scoped 🚫** — As the owner, I want DKB's credit card statements recognized and filed under the card's account, so the card's statements are in the app.

**Notes:** 88 statements of the DKB Visa card, in two layouts of file name. They are statements of the card account, not bank documents (US-21) (owner, 2026-12-22).

De-scoped (owner, 2026-12-23): it would give little besides filing. The card's last statement is from May 2022, so no statement of it is ever checked for being missing (US-30), and no story imports it. Its four cards, one after the other, print no number that could tell the app their one account. The statements are filed by hand instead, many at once (US-90).

### US-87 — Recognize HypoVereinsbank's documents

**Done ✅** — As the owner, I want HypoVereinsbank's statements and documents recognized and filed, so my HypoVereinsbank archive is in the app.

**Acceptance criteria:** checked as US-18 and US-21 are: by automated tests on samples made from the owner's real documents, with names, addresses, account numbers and amounts replaced, at least one per kind; and by a run over the owner's HypoVereinsbank folder.
- Statements of the HVB Giro are recognized (US-79), in all their layouts from 2007 to 2019: the period is the "Umsatzzeitraum" they are headed with, the opening balance "Ihr alter Kontostand", the issue date the "Datum" beside the number; the IBAN is the account's, wherever on the statement it is printed.
- HypoVereinsbank's letters are bank documents of the bank: notices of changed conditions as changes of terms, the others as letters; each dated by the day it was delivered ("Zugestellt am"), else by the month it is headed with, else by its file's name (US-79).
- `check statements` files every HVB Giro statement under HVB Giro, by the number and IBAN it has in KMyMoney; `check documents` lists every other HypoVereinsbank PDF, and the owner looks through the list and finds nothing filed wrong.

**Notes:** 131 PDFs, nearly all statements of the HVB Giro, older ones without IBAN (owner, 2026-12-22). Every statement prints its IBAN after all, the three oldest at their end, in the closing lines (2026-12-23). The statements and the other PDFs share one folder, which is listed among both the statements' and the documents' folders; `check statements` then reports the two PDFs left to file as problems, and the owner accepts that (owner, 2026-12-23). Decided while building it, and confirmed by the owner (2026-12-23): HypoVereinsbank's four "Kundeninformation" letters are dated by the day they were delivered; the three about changed conditions are changes of terms, the one about deposit protection a letter; the 2014 notice of changed general terms prints no date and is dated by its file's name, which has the date right after a word; the export of the online banking's transactions and the note on church tax, which does not name the bank, are left to file.

### US-88 — Recognize 1822direkt's documents

**Done ✅** — As the owner, I want 1822direkt's statements and documents recognized and filed, so my 1822direkt archive is in the app.

**Acceptance criteria:** checked as US-18 and US-21 are: by automated tests on samples made from the owner's real documents, with names, addresses, account numbers and amounts replaced, at least one per kind; and by a run over the owner's 1822direkt folder.
- Statements of the Tagesgeld account are recognized (US-79), in both their layouts: until August 2008 of the month they are headed with ("Auszug 2007-02"), the opening balance the "Anfangssaldo" with its "H" or "S"; from September 2008 of the period of their "Umsätze vom … bis …", the opening balance the "Anfangssaldo vom …". Neither prints the day it was issued, so each is issued on its period's last day.
- 1822direkt's letters are bank documents of the bank: notices of changed interest as interest changes, notices of changed terms as changes of terms, the yearly information sheets on deposit protection as terms and conditions, as other banks' are, the others as letters; each dated by the day it is written ("Frankfurt, 27. März 2007", or a date on a line of its own), else by the month it is written in ("Frankfurt, November 2008"), else by its file's name (US-79).
- `check statements` files every statement of the Tagesgeld account under it, by the IBAN it has in KMyMoney; `check documents` lists every other 1822direkt PDF, and nothing is filed wrong.

**Notes:** 129 PDFs: statements of the Tagesgeld account, notices of interest changes, changes of terms and letters (owner, 2026-12-22). From 2016 the statements print the IBAN on the account's line, in place of its number (2026-12-23). Decided while building it, and confirmed by the owner (2026-12-23): the statements and the letters share one folder, listed among both the statements' and the documents' folders, as for HypoVereinsbank, so `check statements` reports the eight PDFs left to file as problems; these are five advertisements (Allianz, AXA, HanseMerkur, the referral for a mortgage, the news of the online banking) that print no date and whose files' names give none, and three PDFs the reader cannot read; the yearly letters on deposit protection, which hold the "Informationsbogen für den Einleger", are filed as terms and conditions, as that sheet is from the other banks; the letter on the new tax on capital gains, dated only "Frankfurt, November 2008", is dated the first of that month; all of 1822direkt's letters are its own, none about the Tagesgeld account.

### US-89 — Recognize the documents of the small senders

**Done ✅** — As the owner, I want the documents of BHW, Union Investment, Bank of Scotland, ATB, Storebrand, Postbank and Wüstenrot recognized and filed, so their archive is in the app too.

**Acceptance criteria:** checked as US-18 and US-21 are: by automated tests on samples made from the owner's real documents, with names, addresses, account numbers and amounts replaced, at least one per sender; and by a run over the owner's folders of the seven senders.
- The statements are recognized (US-79), each under the bank's name as KMyMoney has it (BHW Bausparkasse, Bank of Scotland, ATB, Wüstenrot), or as the bank names itself where KMyMoney has none (Postbank):
  - BHW's yearly statements of the Bausparvertrag: from the day of its "Umsatzverlauf seit dem …" to its "Kontostand per …", the opening balance its "Saldovortrag", issued on the date on a line of its own ("31. Dezember 2021").
  - Bank of Scotland's yearly statements of the Tagesgeld account: of the year of their "Auszugsnummer: 2013-1" up to their "Datum", the opening balance their "Alter Saldo", issued on their "Datum".
  - ATB's lists of the account's transactions ("Kontobewegungen"), its only statements: from their "Startdatum" to their "Enddatum", the opening balance their "Anfangssaldo", issued on their "Datum"; they print no IBAN, so they are filed by the account's number alone (US-79).
  - Postbank's statements of the Girokonto: they print no period, only their "Datum", which they end on and are issued on, so they have no start, as an account's first statement has none (US-18); the opening balance their "Alter Kontostand".
  - Wüstenrot's yearly statements of the Bausparvertrag, inside its yearly letter: from the day of their opening "Guthaben" to that of "Ihr Guthaben", issued in the month they are dated ("Im Januar 2020"), on its first day.
- The other documents of the seven are bank documents (US-21), under the account they name where the app reads one (Union Investment's depot by its "UnionDepot" number; the one ATB account a tax summary names), else under the bank; each dated as it is written, else by its file's name (US-79): BHW's letters by their "Datum"; Bank of Scotland's terms by their "Stand:"; Union Investment's by the month they are dated ("Im Februar 2023"), else by a date written out on a line of its own ("31. Dezember 2022"), as a line of digits alone may be a birth date; Storebrand's by their "Vår dato". Tax summaries are of the year they cover; depot reports, transaction notices, terms and letters as the other banks' are.
- `check statements` files every statement it reads under its account in KMyMoney, BHW Dispo maXX, Bank of Scotland, ATB and Victoria Bauspar, by their IBANs or numbers there; Postbank's statements wait to be filed until the owner gives Postbank Girokonto its number in KMyMoney (US-79); `check documents` lists every other PDF of the seven, and nothing is filed wrong.

**Notes:** About 110 PDFs together: BHW 30, Union Investment 22, Bank of Scotland 22, ATB 18, Storebrand 10, Postbank 7, Wüstenrot 3. One story for all seven, after the large senders, with at least one sample per sender (owner, 2026-12-22). Decided while building it, and confirmed by the owner (2026-12-23): ATB's two lists of transactions are its statements, though the first runs over two years and overlaps the second; its list of both accounts from 2010 is left to file. Postbank's statements are of no period but the day they end on. Wüstenrot's yearly letter of 2022 holds only the tax summary, which prints its year apart from its heading, and is left to file. BHW's yearly statements of 2019 and 2020, its tax summary and four more PDFs cannot be read by the PDF reader; BHW's letters are under the bank, as the contract number they print is not that of the account in KMyMoney; one names the owner's account at ING Diba, as the one it debits, and is left to file, as documents naming two banks are. Union Investment's yearly letters on the Riester contract are letters under the depot, as is every document naming the UnionDepot. Storebrand's documents are under the bank, as KMyMoney has no account for the pension. The forms of all seven, the owner's own letters to them and the terms printing no date are left to file. The owner's letters to BHW naming the new account at N26, and a Minveo form naming the old one at ING Diba, were filed as N26's and ING Diba's letters, or would have been: N26 and ING Diba are now told by how they name themselves, "N26 Bank AG", "ING-DiBa AG" and the like, and their own documents are filed as before.

### US-81 — Import BHW statements

**Done ✅** — As the owner, I want transactions imported from BHW statements, so the BHW Dispo maXX account needs no transfers derived from other accounts.

**Acceptance criteria:** checked by automated tests on samples made from the owner's real statements, with names, addresses, account numbers and amounts replaced; the real statements never go into the repo.
- BHW's yearly statements are imported as DNB's, N26's and DKB's are (US-23): one whose period ends on 1.1.2025 or later as soon as it is filed, those already in the archive read once; one ending before only filed. They are read by the reader `check kmymoney` uses for them (US-63): each booking with its date, amount and text, "Saldovortrag" as the opening balance and "Kontostand per" as the closing one.
- The checks and flags of the other imports apply (US-31–US-34): the first imported statement's opening balance against KMyMoney's balance of BHW Dispo maXX on 31.12.2024.
- BHW Dispo maXX stays marked "no statements imported" (US-80). Its transfers are derived from the other accounts' statements for every day no imported statement of it covers: before its first, and after its last until the next yearly statement comes. When that statement is imported, the derived legs of its period give way to its transactions, with the interpretations carried over as in US-80.
- Run locally over the owner's folder, the 2025 statement is imported and adds up, and `check statements` reports no problem.

**Notes:** The owner intends to write this importer later; until then BHW Dispo maXX is an account without imported statements (US-80) (owner, 2026-12-20). Brought into step 2 (owner, 2026-12-23): of the banks whose statements US-63 reads, only BHW is still in use (Diba Extra and Victoria Bauspar are closed; Minveo is US-82), so only its reader becomes an importer. KMyMoney's balance on 31.12.2024 matches the 2025 statement's opening balance (owner, 2026-12-23). BHW sends one statement a year, so the account's balance would lag a year behind without derived legs in between; the derived legs carry it until the statement comes (owner, 2026-12-23). Decisions taken while building it, confirmed by the owner (owner, 2026-12-23): whether a day is covered is judged by the day of the other account's leg, as the derived leg is booked on it; a payment booked by BHW on another day around the turn of the year, inside or outside the yearly statement, is then an open transfer or derived on top of the imported one. BHW collects by direct debit on the day itself, so this does not happen in the owner's statements. The rule holds for every account without imported statements, not only BHW: a gap between two imported statements gets derived legs too. BHW's payee is the first line of what it booked, as it names no other party.

### US-90 — File several documents at once

**Done ✅** — As the owner, I want to choose several documents in the list of documents to file and file them all under one account I select, so a batch the app does not recognize, such as DKB's 88 credit card statements, is not filed one by one.

**Acceptance criteria:**
- In the list of documents to file (US-19), the owner ticks several documents, or all of them, and files them together with one form: their bank, their account or none, and their type (statement or bank document, with the bank document's type), given once for all.
- Each document is dated by the date in its file's name, read as US-79 reads it: a bank document's date, or a statement's period that ends on that day and has no first day. The three layouts of the DKB card statements' names ("…_per_2010_04_22", "…_per_22_12_2008", "…_per_22.12.2008") are read so.
- A ticked document whose name has no date is not filed: it stays in the list, and the result names it; the others are filed.
- Each document filed so is in the archive (US-20), only filed, never imported, and no longer in the list, as one filed by hand alone.
- Run over the owner's folder, the 88 files of the DKB Visa card's credit card statements are filed in one go under DKB Visa, each with the day of its name as its period's end: 86 statements, as two files are copies of others under another name and kept once (US-18).

**Notes:** Takes the place of US-86 (owner, 2026-12-23). Bank, account and type are given once; dates come from the file names, not from the documents' text, and are not given one by one (owner, 2026-12-30).

### US-91 — Upload a zip of documents

**Done ✅** — As the owner, I want to upload a zip of documents, such as a bank's "Dokumentenmappe", and have each PDF in it handled as if I had uploaded it on its own, so I need not unpack it first.

**Acceptance criteria:**
- A zip in an upload (US-17) is unpacked: each PDF in it is recognized, filed or put in the list of documents to file as if uploaded directly, with a result line of its own, named by its path in the zip.
- The zip itself is not kept, only the PDFs in it; the rule for what is already there (US-18) holds for each, so PDFs in two overlapping zips are kept once.
- A file in the zip that is not a PDF, or a zip in the zip, is named in the result as not read.
- A PDF dated by its file's name (US-79) is dated by its name in the zip.
- `check documents` reads the zips in the owner's folder the same way.

**Notes:** The trade notices of the Minveo depot from May 2024 to May 2025, 129 PDFs, are only in two such zips, which overlap; US-82 needs them for the units of its trades. Asked for as the most comfortable way, rather than unpacking them once (owner, 2026-12-26).

### US-92 — Propose a new account from a statement

**Done ✅** — As the owner, I want the app to propose a new account, filled in from the statement, when a statement names an account the ledger does not have, so a new account takes one tap to confirm and I can add to it later.

**Acceptance criteria:**
- A recognized statement whose account the ledger does not have shows, in the list of documents to file (US-19), a proposed account filled in from the statement: its bank, whether it is an account or a depot, its number and IBAN, its currency, the opening balance of its first statement, and a name made of the bank and the statement's name for the account (such as "Minveo Verrechnungskonto").
- One tap confirms the account as proposed, and the statement is filed under it; each field can be changed before.
- A statement that names two accounts, such as a depot and its cash account, proposes both, linked as depot and cash account (ADR-0013); one of them the ledger already has is taken as it is.
- On an account's page the owner can change its name, its number, its IBAN and the cash account of a depot.
- An account made so is like any other: its statements are imported once an importer exists for them.

**Decisions:** US-92 → [ADR-0013](adr/0013-a-depots-money-is-an-account-of-its-own.md)

**Notes:** Builds on US-19, where the owner types the new account's name and only bank, currency and number come from the statement. Asked for instead of setting up Minveo's accounts in KMyMoney, so new accounts work the same way after the cutover (owner, 2026-12-26). A depot has no page until US-61, so its cash account is chosen on the cash account's page (owner, 2026-12-26). Decided while building it, and confirmed by the owner (2026-12-26): whether a proposed account is an account or a depot is shown but not changed, as a cash account made a depot would never match its own statements; a number or IBAN changed so that the statement would no longer be filed under the account is refused; the name is the bank and the name the latest waiting statement prints for the account (DNB, ING Diba and DKB's later layout print one), else the bank alone, with the number added if another account has that name; a statement of an account the ledger has that names a depot it lacks waits in the list, proposing the depot, and is not filed under another account meanwhile; a depot the ledger has is linked to the new cash account only if it has none; a statement is never filed under a depot. Until US-85 reads a depot from Minveo's statements, the two accounts are checked by tests only.

## Reconciliation

### US-31 — Check a statement's completeness

**Done ✅** — As the owner, I want each statement's opening balance plus its transactions checked against its closing balance, so a misread statement is found.

**Acceptance criteria:**
- Every imported statement is checked when it is imported and whenever it is read again (US-28): its opening balance plus all its transactions must give its closing balance, to the cent. For a statement that starts before the cutover, its transactions before 1.1.2025 count too, though only the later ones are imported (US-23).
- A statement that fails is flagged (US-34). The flag cannot be accepted by hand: it is cleared only by reading the statement again with a fixed importer.

### US-32 — Check continuity between statements

**Done ✅** — As the owner, I want each statement's opening balance checked against the previous statement's closing balance, so a missing statement is found.

**Acceptance criteria:**
- Every imported statement's opening balance must equal the closing balance of the account's statement before it, by period. A replaced statement (US-27) is skipped; the first statement after the cutover is checked by US-33 instead.
- The check runs again for the neighbours whenever a statement of the account is imported, replaced or read again, so uploading a missing statement clears the flag by itself.
- A statement that fails is flagged (US-34) on the later of the two statements.

### US-33 — Check the first statement against KMyMoney

**Done ✅** — As the owner, I want the first statement after the cutover checked against KMyMoney's balance on 31.12.2024, so the conversion and the imports fit together.

**Acceptance criteria:**
- For each account with history from KMyMoney, the first imported statement's balance on 31.12.2024 must equal the account's balance in the ledger on that day: its opening balance, plus for a statement that starts before the cutover its transactions booked up to 31.12.2024.
- The check runs again after every conversion (US-13) and whenever that statement is imported, replaced or read again.
- A statement that fails is flagged (US-34). An account opened after the cutover has no such check: it starts at the opening balance of its first statement (US-19).

### US-34 — Flag unreconciled statements

**Done ✅** — As the owner, I want a statement that fails a check imported anyway but flagged with the difference and the likely reason until resolved, so nothing blocks my work and nothing is hidden.

**Acceptance criteria:**
- A statement that fails a check (US-31–US-33) is imported anyway and flagged with the check, the difference and a likely reason:
  - completeness: "probably read with the wrong sign" with the transaction, if the difference is twice one transaction's amount; "probably read twice" with the transaction, if it equals one transaction's amount; otherwise "probably a transaction not read";
  - continuity: "statement missing" with the period or number, if the periods or statement numbers leave a gap (as in US-30); "periods overlap", if they overlap; otherwise only the difference;
  - against KMyMoney: "probably in KMyMoney" with the transaction, if one transaction of the account's last month in KMyMoney equals the difference; otherwise only the difference.
- The things to do have a line with the number of flagged statements, leading to their list. The flag and its reason show on the statement in the statement archive and on the account's page.
- The transactions of a statement that fails the completeness check are marked as possibly changing, in the transaction list and in their details.
- A failed continuity check or check against KMyMoney can be accepted by the owner with a reason of their own, such as "DNB issued no statement for March"; the flag is then gone and the reason shows with the statement. Accepting is an interpretation and can be taken back. A failed completeness check cannot be accepted.
- A flag clears by itself as soon as its check passes: after an importer fix (US-28), an uploaded missing statement or a conversion with KMyMoney fixed.

**Notes:** Transactions from a statement that fails the completeness check are marked as possibly changing. Facts cannot be edited, so a flag clears by what changes them; accepting is only for what nothing can fix, such as a statement the bank never issued or an old difference in KMyMoney. A statement that does not add up always means the importer is wrong, so it cannot be accepted (owner, 2026-12-20). Only simple likely reasons, from the difference itself (owner, 2026-12-20). US-31 shows a failed completeness check with its difference on the statement in the statement archive; the rest of flagging is here (2026-12-21). US-32 likewise shows a failed continuity check on the later statement, with the difference and leading to the statement before it (2026-12-21). US-33 likewise shows a failed check against KMyMoney on the account's first statement, with the difference (2026-12-21). An acceptance holds for the difference it was given at: a statement failing the same check by another difference is flagged again, so an old reason never hides a new problem (owner, 2026-12-21).

## Categorizing

### US-35 — Derive the payee from the statement text

**Done ✅** — As the owner, I want a clean payee name derived from the statement text, which is kept unchanged, so one shop is one payee whatever branch or card appears.

**Acceptance criteria:** checked by automated tests on the samples of US-23–US-26.
- Every imported transaction gets a payee, in three steps. The statement text is cleaned by rules for each bank: card numbers, dates and times, terminal and branch numbers and prefixes such as "Visa" or "Kartenzahlung" are dropped, and the place where it can be told apart. If an earlier transaction with the same cleaned text has a payee, the new one gets that payee. Otherwise the cleaned text becomes a new payee.
- Earlier transactions are the pairs of statement text and KMyMoney payee from the check against KMyMoney (US-29), every imported transaction since, and every renaming and merging of payees (US-37).
- The statement text stays as printed; the transaction list shows the payee, the details show both.
- Transfers between the owner's own accounts get no payee (US-44–US-47).

**Notes:** KMyMoney's memos are mostly typed by hand, not the bank's text: on the DNB current account they are mostly empty, on N26 and DKB short notes such as "Leonidio - Essen" or "Paypal"; only ING Diba 2020–2022 has the bank's text. So the payees of the history alone cannot be found again from a statement text, and the pairs of US-29 teach the app instead: about 1,200 for the DNB current account in 2023–2024 alone (owner, 2026-12-20). Until transfers are matched (US-44), an imported transfer gets a payee like any other transaction; matching it takes the payee away (owner, 2026-12-21).

### US-36 — Look through intermediaries

**Done ✅** — As the owner, I want the party behind Vipps or PayPal as the payee, so such payments can be categorized like any other.

**Acceptance criteria:**
- Where the statement text names the party behind Vipps or PayPal (DNB's "Vipps:<shop>", PayPal's "Ihr Einkauf bei <shop>"), the payee is derived from that part of the text, as in US-35.
- Where it does not, the payee is the intermediary, marked as one. Its transactions are never categorized automatically and never get a proposal from the intermediary's history: they always go to the review list (US-40).
- The payee of a single transaction can be set by hand to an existing payee or a new one. This is an interpretation and teaches nothing for the next transaction with the same text.

### US-37 — Rename and merge payees

**Done ✅** — As the owner, I want to rename a payee and merge two payees into one, so the payee list stays clean.

**Acceptance criteria:**
- A screen from the menu lists the payees with their number of transactions; it works on the phone too.
- A payee can be renamed; its transactions, history from KMyMoney included, carry the new name.
- A payee can be merged into another: its transactions, and the statement texts that led to it, go to the remaining payee, so later transactions with those texts get the remaining payee (US-35).
- Generic payees taken over from KMyMoney, such as "Supermarked", are cleaned up this way.

### US-38 — Categorize unambiguous payees automatically

**Done ✅** — As the owner, I want a transaction categorized automatically when its payee has always had the same category, visibly marked, so I only look at the rest.

**Acceptance criteria:**
- An imported transaction is categorized automatically when its payee has at least two earlier transactions in the same direction (money out or money in) and all of them have the same category. Earlier transactions are the history from KMyMoney, the pairs of US-29 and everything categorized since; a change by the owner counts at once.
- An automatic category is marked as such in the transaction list and the details, and stays marked until the owner changes it.
- Transfers, intermediaries without a named party (US-36) and parts of a split are never categorized automatically.

**Notes:** Each of KMyMoney's transactions counts once: its pair (US-29) adds nothing to the history's transaction of the same day before the cutover, nor to the imported transaction KMyMoney's category was taken over onto. An earlier transaction split into several categories counts as one with another category. "Earlier" means already categorized, whatever its date: a January transaction is categorized too once the owner has categorized two later ones alike. An automatic category is worked out again whenever the ledger changes, so it changes or goes when the payee's earlier transactions no longer agree (owner, 2026-12-21).

### US-39 — Propose a category

**Done ✅** — As the owner, I want the most likely category proposed for a transaction whose payee is ambiguous, so confirming is one tap.

**Acceptance criteria:**
- A transaction whose payee has earlier transactions in the same direction, but with more than one category or only one, gets a proposal: the category used most often for that payee, the most recent one on a tie.
- A transaction of a new payee gets no proposal and stays without category.
- A transaction whose payee is an intermediary without a named party (US-36) gets no proposal from the intermediary's history and stays without category.
- A proposal counts as not reviewed until the owner confirms it (US-40).

**Notes:** A proposal shows as the transaction's category, marked as proposed in the transaction list and the details, which say why. Earlier transactions are those US-38 counts, a transaction split into several categories counting for none of them, so a payee with only splits gets no proposal. "The most recent one on a tie" is the tied category used last. A proposal is worked out again whenever the ledger changes, as an automatic category is, so it turns automatic once the payee has had one category often enough. Like an automatic category, it is nothing the owner set: a transaction gone on reading a statement again does not list it (US-28) (owner, 2026-12-21).

### US-40 — To-review list

**Done ✅** — As the owner, I want a list of transactions with a proposed or missing category, so I can work through them, also on the phone.

**Acceptance criteria:**
- The review list holds every transaction from 2025 on without a category or with a proposed one. Automatic categories are not on it; the transaction list can be filtered to show them.
- The list is grouped by payee, the payee with the most transactions first. A group shows its proposal once; one tap confirms it for the whole group. Each transaction can also be opened and set on its own (US-41).
- A transaction leaves the list once confirmed or set. The things to do have a line with the number of transactions to review, leading to the list.
- A transaction proposed as a leg of a transfer is reviewed with the transfers (US-47), not here.
- A payee whose last transaction was split shows "split last time" (US-42).

**Notes:** A group shows each category proposed for its transactions once, with how many it is for, as money out and money in may have different proposals (US-39); a tap confirms it for those it is proposed for. A confirmed proposal is the owner's category: it counts at once for the payee's other transactions, as one set by hand does, and may make them automatic. A transaction opens at its row on its account; setting its category there comes with US-41. "Split last time" means the payee's last transaction categorized by the owner or by KMyMoney has more than one part. The list is also in the menu, and its line of the things to do can be dismissed as the others can (2026-12-21). Intermediaries without a named party (US-36), and transactions without a payee, form one group each like any payee, sorted by their number of transactions: each transaction in them is still set on its own (owner, 2026-12-21).

### US-41 — Set a category with taps

**Done ✅** — As the owner, I want to set or change a transaction's category with a few taps, so categorizing works well on the phone.

**Acceptance criteria:**
- Choosing a category offers first the categories used most for this payee, then those used most overall, then the whole tree; a search box searches the German and the Norwegian names alike.
- A category can be set or changed on any transaction, history from KMyMoney included, from its details and from the review list, on the desktop and on the phone.
- A category set or changed by the owner is no longer marked automatic or proposed.
- When a later issued statement replaces one in the ledger (US-27), a transaction of the replaced one that is gone while carrying an interpretation is shown with it on the upload's line, as in US-28.

**Notes:** The last criterion moved here from US-27, as before this story no interpretation can be set on an imported transaction (owner, 2026-12-20). On the account, the category on a transaction's line is the control that sets it, whether or not the transaction opens: a transaction still opens only with more to show (US-73) (owner, 2026-12-21). A transfer takes no category, and a split is changed as a split (US-42), not set to one category here (owner, 2026-12-21).

### US-42 — Split a transaction

**Done ✅** — As the owner, I want to split a transaction into parts with their own categories, so a shopping trip with groceries and household goods is counted right.

**Acceptance criteria:**
- From a transaction's details, a split adds parts, each with an amount, a category and a note of its own. The last part always holds what is left, so the parts add up to the transaction's amount; parts may have opposite signs (interest in, fees out), and two parts may have the same category.
- The payee stays the transaction's, one for all parts.
- The statement's amount is never changed; undoing the split brings back a single category.
- A split is never made or proposed automatically.

**Notes:** Of KMyMoney's split transactions only 17 split between categories, all before 2019, each part with a note of its own and never with a payee of its own; all the others, and every one since 2019, are securities bought or sold with their load or fee. A part that goes to an own account, such as a fund bought with its load or a transfer with a fee deducted, comes with the transfers (US-44–US-49) and the securities of step 4, not here (owner, 2026-12-20). A split is started from the category picker on a transaction's line, as well as from its details, as a transaction with nothing more to show does not open (US-73); the review list offers no split. An amount typed without a sign goes in the transaction's direction, so a purchase's parts are typed without a minus; one with a sign is taken as signed. Undoing a split gives the whole transaction the first part's category. When reading a statement again corrects a split transaction's amount (US-28), the last part takes up the difference. The conversion from KMyMoney (US-13) does not yet take over the notes of its 17 splits (2026-12-21).

### US-43 — Create and rename categories

**Done ✅** — As the owner, I want to create, rename and move categories, always with a German and a Norwegian name, so the category set can grow.

**Acceptance criteria:**
- A screen from the menu shows the category tree; it works on the phone too.
- Categories nest to any depth. A category is created under any other or at the top, always with a German and a Norwegian name.
- A category can be renamed in either language, and moved under another category or to the top, taking its subcategories along; never under itself or one of its own subcategories.
- A category can be merged into another: all its transactions move over, history from KMyMoney included, and what the app learned for payees follows.
- A category can be deleted; while transactions use it, a warning names how many will be left without a category, and they then go to the review list (US-40).
- Until the app is used for real, the mapping file (US-15) can keep KMyMoney's deeper levels.

**Notes:** The one-level limit of US-14 is lifted: it had no reason recorded, and KMyMoney nests deeper, as in Wohnen › Nebenkosten › Strom (owner, 2026-12-20). Renaming and moving are one form: both names and where the category is. Two categories beside each other never share a name in either language, whatever its case; elsewhere in the tree they may. A category with subcategories is neither merged nor deleted: its subcategories are moved, merged or deleted first. Deleting leaves a split with a part in the category without a category whole, its other parts gone too; KMyMoney's pairs (US-29) in it then teach no category. The warning's number counts every transaction with a part in it, a category the app guessed included; the app may guess an imported one's category anew from the payee's other transactions. Only those from 2025 on go to the review list, as it holds no others (US-40). The criterion that reports count a category's transactions together with those of its subcategories moved to US-50, as there are no reports yet. The draft of the mapping file keeps every level KMyMoney has below its top group; a parent deeper down is named by its German names from the top, as in `Wohnen:Nebenkosten` (2026-12-21). KMyMoney's pairs name their categories as the mapping file does, so sending them again (US-29) after a category was renamed, moved, merged or deleted is refused, or, if one of that name was created again, teaches it again; that is fine, as until the app is used for real the owner can convert again first (owner, 2026-12-21).

### US-83 — Generic payees

**Done ✅** — As the owner, I want to mark a payee such as "Supermarked" as generic, so the shops KMyMoney lumped under it get payees of their own again.

**Acceptance criteria:**
- On the payee screen (US-37), a payee can be marked as generic, and the mark taken back.
- KMyMoney's pairs naming a generic payee teach nothing (US-35), as those naming an intermediary do not (US-36): an imported transaction whose text they led to gets the payee its cleaned text leads to instead, a new one if there is none, and so do the transactions imported since.
- A generic payee also leads nothing to itself by the names it had or that were merged into it (US-37).
- The history's transactions keep the generic payee until renamed, merged or set by hand.
- A generic payee is never merged into another, nor another into it.

**Notes:** KMyMoney's pairs (US-29) map the texts of many shops to one generic payee: renaming or merging it moves all of them at once, and setting a payee by hand teaches nothing, so only a mark that stops the pairs from teaching splits it up. Editing the pairs themselves means fixing KMyMoney's payees and sending them again (owner, 2026-12-21).

Decisions taken while building it, confirmed by the owner (owner, 2026-12-22): a pair naming the generic payee by a name it had, or one merged into it, teaches nothing either. A generic payee stays on the payee screen without transactions, so its mark is kept, as one renamed is; converting again (US-13) drops the mark, as it drops what was renamed. An intermediary (US-36) is never marked, as its pairs teach nothing anyway. KMyMoney's pairs naming it, by any of its names, still count for its categories (US-38, US-39), as its history does. Taking the mark back gives it back the imported transactions its pairs led to, but not one whose payee the owner set by hand meanwhile.

## Transfers

### US-44 — Match transfers in one currency

**Done ✅** — As the owner, I want the two legs of a transfer between my accounts in the same currency matched automatically when unambiguous, so transfers are not counted as income or spending.

**Acceptance criteria:**
- Money going out of one of the owner's accounts and the same amount coming into another of them, in the same currency, with booking dates at most 5 days apart, are matched as one transfer when exactly one candidate fits on each side.
- An automatic transfer is marked as such. Neither leg counts as income or spending, gets a payee or a category, or goes to the review list (US-40).
- Where more than one candidate fits, the legs are proposed as a transfer instead (US-47).
- Matching runs whenever a statement is imported, replaced or read again; a leg is in at most one transfer.

**Notes:** Decisions taken while building it, for the owner to confirm (2026-12-21): a matched transfer is one transaction of two legs, as the history's transfers are, each leg keeping the booking date its statement gives it, the transaction that of the day the money left. Matching runs at the end of every change to the ledger and is worked out anew each time, as payees are: a transfer matched before is taken apart again when another leg comes to fit too (both are then proposed), or when one of its legs leaves the ledger with its statement. Only imported transactions are matched, not the history. A transaction the owner gave a category or a payee, or KMyMoney a category (US-29), is never matched: that says it is income or spending. Until the list of US-47 exists, legs that are only proposed stay ordinary transactions, with a payee and in the review list.

### US-45 — Exchange rates on demand

**Done ✅** — As the owner, I want exchange rates fetched when a view needs them and kept, so conversions work without a schedule.

**Acceptance criteria:**
- Exchange rates come from Norges Bank, whose daily rates are against NOK. A rate is fetched when a match or a view needs it and kept for good; a day without a rate (weekend, holiday) uses the last banking day before it.
- Without a connection, what needs a missing rate says so and works again once the rate can be fetched.

**Decisions:** US-45 → [ADR-0007](adr/0007-fly-io-stop-when-idle-sqlite.md)

**Notes:** Norges Bank rather than the ECB, as the main account is in NOK (owner, 2026-12-20).

Decisions taken while building it, for the owner to confirm (2026-12-21): nothing shows a rate yet; the first to ask for one are the matching of US-46, the exchange cost of US-49 and the reports of US-53, and each says there that a rate could not be fetched. A rate is kept per day, a weekend or holiday with that of the banking day before it, looked for up to 14 days back; a day is kept only once it is over, so a rate not yet published today is fetched again later. A currency Norges Bank publishes per 100 units (such as SEK) is kept per unit. A currency Norges Bank has no rate for is told apart from no connection.

### US-46 — Match transfers between currencies

**Done ✅** — As the owner, I want the two legs of a NOK↔EUR transfer matched automatically when their amounts fit the day's exchange rate and there is only one candidate, so cross-currency transfers need no work.

**Acceptance criteria:**
- Money going out of one of the owner's accounts in one currency and coming into another in a different one, with booking dates at most 5 days apart, is matched as one transfer when the two amounts are within 3% of each other at the reference rate of the day the money left (US-45), and exactly one candidate fits on each side.
- Otherwise, with more candidates or a larger difference, the legs are proposed as a transfer (US-47).

**Notes:** Rare: seven in all of KMyMoney, recently DKB to DNB in 2022 and twice in 2025 (owner, 2026-12-20).

A larger difference is proposed only up to 10%; two legs further apart are no transfer, or every payment in euros would be proposed against the salary (owner, 2026-12-21).

Decisions taken while building it, for the owner to confirm (2026-12-21): the difference is measured against the outgoing leg, both legs valued in NOK at the rates of the day the money left. A leg is matched automatically only when its one candidate is within 3% and nothing else is within 10%, nor fits in its own currency; otherwise all its candidates are proposed. When Norges Bank cannot be reached, the legs that need a rate it could not fetch are not matched, not even in their own currency, while those whose rates are kept are matched as usual; and the things to do have a line saying the exchange rates could not be fetched and transfers between currencies wait; Norges Bank is asked again with the next change to the ledger, at the latest when the app next starts, which matches them and takes the line away. A currency Norges Bank has no rate for is never matched to another and gets no line.

### US-47 — Review proposed transfers

**Done ✅** — As the owner, I want to confirm or reject a proposed transfer when the match is ambiguous, so wrong matches are not made silently.

**Acceptance criteria:**
- A list of the proposed transfers shows each leg with its candidates; one is confirmed, or all are rejected. A rejected leg goes to the review list as income or spending (US-40).
- Two transactions can also be joined into a transfer by hand, and a transfer can be undone; both legs then go to the review list.
- In the review list, a transaction can be set to a transfer to one of the owner's accounts instead of a category. This is remembered per payee like a category (US-38, US-39), so the next such transaction is matched by itself.
- The things to do have a line with the number of proposed transfers, leading to the list.

**Notes:** Decisions taken while building it, for the owner to confirm (2026-12-21): legs that are proposed are no longer in the review list, nor categorized automatically, until confirmed or rejected. The list shows, of legs proposed with one another, the one with the most candidates (on a tie, the one going out), its candidates the closest in date first; once it is decided, the others are worked out anew. Rejecting says only that leg is no transfer: its candidates are matched anew without it, and go to the review list if nothing else fits. A transfer the owner confirmed or joined is kept as it is by later matching, until it is undone or one of its legs leaves the ledger with its statement; it is not marked automatic. Undoing works for any transfer of two imported legs, not for the history's; both legs are then never matched again. Joining by hand is offered from a transaction's details, with the imported transactions of their own on the other accounts in the other direction booked at most 14 days apart; any category or payee they had goes. A transaction set to a transfer to an account in the review list is matched only to a leg there, by the rules of US-44 and US-46, and meanwhile shows that account on its line with its other leg missing; until US-48 lists such transfers, nothing else counts them. Only a proposed leg can be rejected, and only an account that is neither closed nor a depot can be chosen. For its payee, what the owner set last in that direction counts, not how often (an intermediary teaches nothing): every one of the payee's transactions in that direction not categorized by the owner becomes such a transfer, until the owner gives one of them a category. KMyMoney's category (US-29) does not take a transaction out of a transfer the owner made or set.

### US-48 — Open transfers

**Done ✅** — As the owner, I want a transfer leg whose other statement is not imported yet kept as an open transfer, so it is neither income nor spending meanwhile.

**Acceptance criteria:**
- A leg is an open transfer when the other party's account number or IBAN in it (US-23) is one of the owner's accounts, or when its payee was set to a transfer to an own account before (US-47); its other leg is not imported yet.
- An open transfer counts neither as income nor as spending; the transaction list shows it as a transfer to that account with the other leg missing.
- Once a statement of the other account is imported, its other leg is matched to it by the rules of US-44 and US-46.
- The things to do have a line with the number of open transfers older than 14 days, leading to their list.
- A transfer to an account without imported statements is never open: its other leg is derived at once (US-80).

**Notes:** Decisions taken while building it, for the owner to confirm (2026-12-22): of what a statement prints, only the other party's IBAN as the importer picks it out counts, so far only N26's; the importers of DNB and DKB pick out none, and their legs are open transfers only by their payee (US-47). The IBAN goes before what was set for the payee; a leg the owner categorized, rejected as a transfer or took out of one is not open. A leg is open as long as it is neither matched nor proposed, whether or not the other account's statements already cover its day: one whose other leg is imported but does not fit stays open, and the line of the things to do brings it up. Two weeks are counted from its booking date. The list shows every open transfer, the oldest first, marking those older than two weeks, which alone the line counts; each leads to its row, where a wrong one is given a category. Until US-80 marks an account as without imported statements, a transfer to such an account (BHW, Minveo) is open like any other and counted after two weeks; the last criterion comes with US-80.

### US-49 — Record the exchange cost

**De-scoped 🚫** — As the owner, I want the exchange cost of a cross-currency transfer recorded as spending under its own category, so the bank's exchange rate does not make money vanish.

**Acceptance criteria:**
- For every transfer between currencies from 2025 on, the exchange cost is the difference between the incoming leg and the outgoing leg valued at the reference rate of the day the money left (US-45). It is spending in the currency of the outgoing leg; a rare gain is negative spending.
- It is under the category "Wechselkurskosten" / "Vekslingskostnad", which the app creates and which can be renamed like any other (US-43).
- It is derived: never entered, and computed again whenever the transfer or the rate changes. It shows with the transfer's details.
- The converted history stays as it is, without exchange costs.

**Notes:** KMyMoney recorded no exchange cost: it kept the rate the bank used, and has no category for it (owner, 2026-12-20).

De-scoped (owner, 2026-12-22): a transfer between currencies keeps the rate the bank used, as in KMyMoney, and records no exchange cost; only the fees the statements print are spending, as transactions of their own. Measured against the reference rate of the day the money left, the transfer of March 2025 showed a gain of 175 EUR, as the krone moved while the money was on its way, and the rate of another day would be as arbitrary. Both legs are facts, so a report can still compare the rate the owner got with Norges Bank's (US-45) without anything recorded.

### US-80 — Accounts without imported statements

**Done ✅** — As the owner, I want transfers to an account whose statements are not imported booked on that account too, so its balance stays right without statements.

**Acceptance criteria:**
- An account can be marked "no statements imported" on its page.
- A transfer to or from such an account, matched or confirmed from the other account's statement (US-44–US-47), also books the leg on it, marked as derived from that statement.
- When such an account is closed and its balance is not zero, the remainder is booked on the closing date as the account's result, a gain or a loss, under a category the owner chooses once, and marked as derived. The closing date is that of the last transfer out, or one the owner sets, which also closes an account still open (US-82).
- When statements of such an account are imported later, its derived legs give way to the imported transactions from the first imported statement's period on, with interpretations carried over as in US-27.
- Transactions are never entered by hand.

**Decisions:** US-80 → [ADR-0008](adr/0008-facts-come-only-from-statements.md)

**Notes:** For BHW Dispo maXX until its importer exists (US-81), the DNB ASK until step 4 (US-55), and the Minveo depot until step 4 (US-82), a robo-advisor whose own transactions KMyMoney never held: only the money paid in and out, and at closing in 2025 the gain as one entry. Entering transactions by hand was discussed and dropped: the closing remainder is the only thing missing, and it follows from the facts (owner, 2026-12-20).

Decisions taken while building it, for the owner to confirm (2026-12-22): the leg is derived as soon as the app knows the transfer's other account, by the other party's IBAN, by what was set for the payee, or set by the owner in the review list; the transfer is then like one matched, without payee or category, and the owner can undo it, which sends the other leg to the review list. Only a transfer in one currency is derived; one between currencies is refused while the account's statements are not imported, as no statement says its amount there: the owner cannot set it, and one found by the IBAN or the payee is income or spending, to review (owner, 2026-12-22). A closed account without imported statements can still be chosen as the other account of a transfer, so the last payouts of a closed account find it. Legs are derived only before the period of the first statement imported in full for the account; from that period on, its imported transactions are matched as usual, and the account the owner set for the other leg stays with that leg, which is all there is to carry over. Marking an account so again undone takes its derived legs and its result away, and its transfers are open again. The result is booked only for an account that is closed, as KMyMoney has it, since the app cannot close an account yet; the owner can set the closing date only on such an account. It is what is left of all its transactions, booked even before a category is chosen, so the balance is right, and never goes to the review list; the category chosen on the page of any such account counts for all, follows a merge, and is gone with a deleted category. Without a closing date nor any transfer out, nothing is booked; nor on a day up to 31.12.2024, which KMyMoney's history covers, so a closing date is set only after it.

## Looking back

### US-50 — Spending by category

**Done ✅** — As the owner, I want income and spending per category for a month, a year or a custom period, so I can see where my money went.

**Acceptance criteria:**
- A report in the menu shows income and spending per category for a month, a year or a period from a chosen first to a chosen last day, in the reporting currency (US-53). It opens on the current month. A transaction counts in the period its booking date falls in, from the history from KMyMoney on as for imported ones.
- The categories form a tree: a category's total includes those of its subcategories, at every level. Opening a category shows its subcategories with their totals.
- A category's total is its money in minus its money out, of whole transactions and of split parts (US-42) alike, so a refund lowers its spending.
- A top category, with everything under it, counts as income when most of its parts bring money in, and otherwise as spending, as in the beancount export (US-9). The report shows the total income, the total spending and the difference between them; each category shows its share of all income or of all spending.
- A proposed category (US-39) counts in that category, and the category shows how much of its total is only proposed.
- Transactions without a category are on a line "Without category" of their own: their money in on the income side, their money out on the spending side.
- Transfers count neither as income nor as spending: matched, open (US-48) or derived (US-80). Neither do legs proposed as a transfer (US-47); the report says how many there are. The result booked when an account without imported statements is closed (US-80) counts in its category.
- The overview (US-70) shows this month's spending so far beside the monthly average of the 12 full months before it; a tap opens the report for this month.
- The report works on the phone.

**Notes:** Adds to the overview (US-70) this month's spending against the months before. A category's transactions count together with those of its subcategories, at every level, here and in US-51; moved here from US-43, as there were no reports yet (2026-12-21). Refined (owner, 2026-12-25): net per category rather than by direction, so a refund is no income; a proposed category counts, as the transaction list shows it; only each category's share, as change over time is US-52's.

KMyMoney's opening balances, booked against its equity, are neither income nor spending: converting (US-13) keeps them as opening balances, as an account made from its first statement has one; this takes effect once the history is converted again (owner, 2026-12-25).

Confirmed by the owner after building it (owner, 2026-12-25): spending is shown as the amount spent, so a category with more refunds than purchases shows a negative amount; the difference is income less spending. Each amount is converted at its own day's rate and rounded on its own, so a total is the sum of the amounts US-51 will show. A category's side is decided by its parts the owner, the history or KMyMoney set, not by those the app only proposes, as in the export. A category with money of its own beside its subcategories shows that money on a line "… direkt" among them, so they add up to it. The number of legs proposed as a transfer leads to their list (US-47). The month and the year are those of the device's day. A result booked at closing (US-80) without a category chosen for results is on the line "Without category".

### US-51 — Drill down into a category

**Done ✅** — As the owner, I want to open a category's transactions from a report, so I can see what is behind a number.

**Acceptance criteria:**
- Every total in a report, that of "Without category" included, opens the transactions behind it: those in the category and its subcategories in the report's period, of all accounts, the newest first. Their sum is the report's number.
- Each line shows the date, the account, the payee, the category and the amount in its account's currency and in the reporting currency. Of a split transaction only the parts in the category show, each with its own amount.
- On each line, the category can be set or changed with the control of US-41, a split included. The report's numbers follow at once.
- Each transaction leads to its row on its account (US-16).
- It works on the phone.

**Notes:** The category is set right there, as a wrong one is most often found in a report (owner, 2026-12-25).

Confirmed by the owner after building it (owner, 2026-12-25): the amount of each category, of each line "… direkt" and of "Without category" on either side opens its transactions; the report's three totals at the top (income, spending, difference) do not. The transactions take the place of the report's two sides, below its totals, until "Zurück zum Bericht"; they stay open while the report follows a change. On the spending side the amounts show what was spent, as the report does, so the lines add up to the total shown. On the phone each transaction takes two lines, and the amount in the reporting currency is left out where it is the account's own. A split transaction's category opens its split, as on the account. A transaction on more than one account leads to its row on the first one that is not a depot.

### US-52 — Category trends

**Done ✅** — As the owner, I want chosen categories per month or per year over all years as a chart and a table, so I can see how my spending changes.

**Acceptance criteria:**
- A screen in the menu shows up to six chosen categories, at any level, per month or per year, from the first transaction in the ledger to today, in the reporting currency (US-53). A category counts with its subcategories, and as income or as spending, as in US-50. The choice is remembered on the device.
- The chart has one line per category in its own colour. Per month, each category also has its moving average over 12 months, so the seasons do not hide the trend.
- Below the chart, a table holds the same numbers: a row per month or year, a column per category.
- The current month or year is marked as not complete.
- A month or year of a category, in the chart or the table, leads to its transactions (US-51).
- It works on the phone; the table scrolls sideways.

**Notes:** Sure's preview "Category trends" was the starting point; it should be better. One line per category rather than stacked bars, so each category's own change can be followed (owner, 2026-12-25).

Confirmed by the owner after building it (owner, 2026-12-26): the current month or year counts whole, not only up to today, so its number is what its transactions add up to. Spending is shown as the amount spent and income as the money in less the money out, as on the report, so a refund lowers spending. The moving average is that of the 12 months up to each month, shown from the 12th month on and not for the month not over yet, which would pull it down; the table shows it below each month's amount too. The table lists the newest month or year first and scrolls within itself, its header and the months' names staying in view. On the chart a tap, or the pointer, picks a month or year, which then shows each category's amount below the chart; that amount opens its transactions, as a cell of the table does. The month or year not over yet is shaded on the chart, its last stretch dashed, and named so in the table. Each category's colour follows the order chosen. The device remembers whether per month or per year too. A category deleted since it was chosen is gone from the choice.

### US-53 — Switch the reporting currency

**Done ✅** — As the owner, I want to switch reports between NOK and EUR, every amount converted at its own day's rate, so totals over currencies are right.

**Acceptance criteria:**
- The overview and every report have a control that switches between NOK and EUR. The switch takes effect at once and is remembered on the device, as the language is (US-7); until it is first used, the app shows NOK.
- Every amount in another currency is converted at the rate of Norges Bank (US-45) of its own day: a transaction at that of its booking date, a balance at that of the day it is shown for. EUR and other currencies are converted through NOK.
- Above the net worth per currency (US-76), the overview shows one total of the net worth in the reporting currency, at the latest rate. When the closed accounts are shown, it includes them.
- An amount whose rate cannot be fetched, or in a currency Norges Bank has no rate for, is left out, and the total it is missing from says which currency is missing. Once the rate can be fetched, the total is complete again.

**Notes:** Wealthfolio's one rate per report was 4.7% off over 2022–2025. Adds to the overview (US-70) one total over all accounts in the chosen currency. Comes first in step 3, so every report is in one currency from the start; switched on each report, not only in the settings, with the per-currency net worth kept below the total as its breakdown (owner, 2026-12-25).

Confirmed by the owner after building it (owner, 2026-12-25): the latest rate is that of yesterday, the last day that is over, as only such a day's rate is kept (US-45): today's would be asked of Norges Bank on every look at the overview. So far the overview is the only screen with the switch; the reports of US-50–US-52 take it up, each converting a transaction at the rate of its booking date. An amount already in the reporting currency, or of zero, needs no rate. A total missing a currency says "Ohne SEK: kein Wechselkurs von Norges Bank.", the same whether Norges Bank cannot be reached or has no rate for it; once it cannot be reached, it is not asked again for the rest of that look at the overview.

### US-67 — Richer visualizations

**Backlog ⏳** — As the owner, I want more charts, such as those in Wealthfolio, so patterns are easier to see.

### US-68 — Budgets

**Backlog ⏳** — As the owner, I want monthly budgets per category, so I can compare spending with a plan.

### US-70 — Overview of my finances

**Done ✅** — As the owner, I want the start screen to be an overview of my finances, so I see where I stand whenever I open the app.

**Acceptance criteria:**
- The start screen shows every open account with its current balance in its currency, grouped by bank; the house loan is in a group of its own (until US-75 lists it under its bank).
- A total per currency shows the net worth in it: accounts count positive, loans negative. Depots are left out until US-61 adds them.
- Closed accounts are left out; one tap shows them too.
- Each account leads to its transactions (US-16).

**Notes:** Starts as the list of accounts and grows with later stories, each saying what it adds: one total in a chosen currency (US-53), this month's spending (US-50), the depots with the value of their securities (US-61). Replaces the things to do as the start screen; those became notifications, US-11 (owner, 2026-12-18).

This is the first screen of the single-page app ([ADR-0006](adr/0006-dioxus-spa.md)): its frame and header come with this story, and the start screen moves into it. The login, the TOTP setup and the recovery codes stay pages of the server; the settings move into the app with US-12.

### US-71 — Search all transactions

**Backlog ⏳** — As the owner, I want to search the transactions of all accounts at once, by payee, statement text or amount, so I find a payment without knowing which account it went through.

**Notes:** Split off from US-16, which searches within one account (owner, 2026-12-18).

### US-75 — Overview ordered by recent activity

**Done ✅** — As the owner, I want the overview to list first what I use most, so the accounts I look at often are at the top.

**Acceptance criteria:**
- The banks are ordered by the number of transactions in their accounts within the last three months, the most first.
- Within a bank, the accounts are ordered the same way; with equal counts the higher balance comes first, and with equal balances the name decides, alphabetically.
- Banks with equal counts are ordered by name.
- A loan is listed under its bank, like any other account there, instead of in a group of its own.
- The accounts at no bank come last, ordered as within a bank.
- Names are ordered alphabetically in the language the app is shown in, regardless of case: in Norwegian æ, ø and å come after z, in German ä goes with a.

**Notes:** Asked for after US-70 (owner, 2026-12-18). Banks are not compared by balance, since their accounts can be in different currencies; within a bank, accounts in different currencies are compared by their balances' amounts alone, which is acceptable (owner, 2026-12-18). The accounts at no bank go last (owner, 2026-12-18). The loans move under their banks (owner, 2026-12-18).

### US-76 — Net worth only in currencies in use

**Done ✅** — As the owner, I want the net worth only in currencies that I still have an open account in, so old currencies don't clutter the overview.

**Acceptance criteria:**
- The net worth shows a currency only if an open account is in it.
- When the closed accounts are shown, the net worth shows their currencies too.

**Notes:** Asked for after US-70 (owner, 2026-12-18).

A closed account that still holds money in a currency no open account is in leaves that money out of the net worth until the closed accounts are shown; that is wanted (owner, 2026-12-19).

## Securities

### US-54 — Convert KMyMoney securities

**De-scoped 🚫** — As the owner, I want my securities, trades, dividends and prices from KMyMoney up to 31.12.2024 in the ledger, so my investment history is not lost.

**Notes:** Depots: ADIG (closed 2006), DiBa, UniProfiRente, DNB aksjesparekonto; funds in EUR, USD and NOK; Bouvet.

De-scoped (owner, 2026-12-18): merged into US-13, because the conversion runs only once, in step 1, and replaces all data.

### US-55 — Import VPS statements

**Done ✅** — As the owner, I want my employer shares' lots and dividends imported from the VPS documents from 2025 on, and those of 2022–2024 checked against the history, so they need no typing and the history is known to be right.

**Acceptance criteria:** checked by automated tests on samples made from the owner's real documents, with names, account numbers and amounts replaced, at least an Endringsmelding, a Melding om utbetaling, a DNB dividend payslip and an årsoppgave; and by a run over the owner's folder.
- A lot on an Endringsmelding of 2025 or later ("Overført") is booked on its day as salary from Bouvet of its amount on the ASK's cash account and a buy of its shares for that amount on the ASK's depot. The salary is categorized as income like any booking; the buy is a trade.
- A dividend of 2025 or later is a distribution of Bouvet on the ASK's cash account, its money income categorized as any booking. A dividend that comes with both a Melding om utbetaling and DNB's payslip is booked once.
- The holding each årsoppgave from 2025 on states for the year end must match the depot's units of Bouvet on that day. If it does not, the depot is listed among the things to do, with the difference. Its market price is kept as that day's price (US-58).
- Documents of 2022–2024 are not imported. A check on the notebook compares each of their lots and dividends, and each årsoppgave's holding, with the history, and names what differs in a local report.
- Run over the owner's folder: the lot of 525 shares of 25.11.2025 and the dividends of 2.205,00 and 514,50 are imported; the depot holds 1.260 shares of Bouvet on 31.12.2025; the check reports on 2022–2024.

**Notes:** The VPS account 01260.3958757 is part of the DNB aksjesparekonto, whose one depot also held the funds of US-94 (owner, 2026-12-29). Bouvet's shares come from its employee share program: once a year a lot paid for out of the salary is moved into the VPS account, as "Overført" on an "Endringsmelding" with its amount and price (265 on 07.12.2022, 264 on 05.12.2023, 206 on 03.12.2024, 525 on 25.11.2025); a dividend comes with a "Melding om utbetaling", from 2025 also with DNB's payslip, and the årsoppgave gives the holding and market price at the year end. A lot is booked as KMyMoney booked it, which the history up to 2024 already holds: salary from Bouvet of the lot's amount into the ASK's cash account, and a buy of its shares for that amount, which is the cost basis VPS reports to the tax office (owner, 2026-12-29). Imported from 2025 on, as the history from KMyMoney holds every lot and dividend up to 2024; the documents of 2022–2024 are checked against it on the notebook, lot by lot, dividend by dividend and against each årsoppgave's holding, in a local report as in US-63; how a difference is handled is decided after the check (owner, 2026-12-29).

Decided while building it, confirmed by the owner (2026-12-29): the salary of a lot has the payee "Bouvet", the company without its legal form, as KMyMoney's salary had, and a dividend the payee "Bouvet ASA", so the two are categorized apart. Both go on 8806449, the ASK's cash account that DNB's payslip and reports name, not on 9710.95.10177, the account VPS's notices print from 2025, which the owner takes to be the VPS account's own; until a document names the cash account, a dividend is booked without money. Shares bought ("Kjøpt", 90 on 06.07.2026) are a buy paid from the cash account, the commission in their cost. The shares each Endringsmelding holds after its change are checked against the depot too, as the årsoppgave's are. A payslip with tax withheld only names the cash account, and is logged; the dividend then comes from VPS's notice alone. The bookings stay while their documents say the same, so what the owner sets on them stays. Run over the owner's folder (2026-12-29): the lot of 525 shares and the dividends of 2.205,00 and 514,50 are imported, the depot holds 1.260 shares on 31.12.2025, and the check finds the 13 lots, dividends and holdings of 2022–2024 agreeing with KMyMoney.

### US-56 — Import Union Investment statements

**Done ✅** — As the owner, I want my UniProfiRente transactions imported from Union Investment statements, so the Riester contract is in the ledger.

**Acceptance criteria:** checked by automated tests on samples made from the owner's real documents, with names, account numbers and amounts replaced, at least a Jahresdepotauszug with a depot fee and one with an allowance; and by a run over the owner's folder.
- The Abrechnung of each Jahresdepotauszug from 2025 on is imported. A depot fee is a sale of its units on the contract's depot, with its money into the contract's cash account, and the fee out of that account as spending. An allowance is income on the cash account and a buy of its units, the load in their cost.
- The cash account must be back at 0,00 after each Abrechnung, and the Abrechnung's "Vortrag" must match the units held at the end of the one before. The units of the Depotauszug must match the depot's at the year end. Anything that does not match is listed among the things to do. The Depotauszug's price is kept as that day's price (US-58).
- The history's "UniGlobal" (symbol UNIGLOBAL, without an ISIN), whose prices are those of UniGlobal Vorsorge, is that security: it gets the ISIN DE000A1C81G1, and the imported trades continue its lots rather than starting a second security.
- The documents of 2022–2024 are not imported. A check on the notebook compares their bookings and year-end units with the history, and names what differs in a local report.
- Run over the owner's folder: the sale of 0,024 units for the fee of 9,00 on 22.12.2025 is imported; the depot holds 219,939 units of UniGlobal Vorsorge on 31.12.2025; the cash account is at 0,00.

**Notes:** The contract is paid up: Union Investment sends one statement a year, the "Jahresdepotauszug" of UnionDepot 75215574 with an "Abrechnung" of Unterdepot 7521557401, whose only bookings in 2023–2025 are the yearly depot fee, paid by selling units of UniGlobal Vorsorge ("Verkauf 9,00", "Depotgebühr -9,00"), and the state allowance now and then ("Kauf aus Zulage 162,17", with a load of 5 %), and whose Depotauszug gives the units and price at the year end. None of its money passes through the owner's bank accounts, so the contract gets a cash account of its own beside its depot (ADR-0013), without statements and always back at 0,00: a fee is a sale of units into it and the fee out of it as spending, an allowance comes in as income and buys its units, the load in their cost; the account at 0,00 after each Abrechnung and the units at the year end are checked (owner, 2026-12-29). Imported from 2025 on, the documents of 2022–2024 checked against the history on the notebook, as for VPS (US-55). KMyMoney holds the fund as "UniGlobal" with the symbol UNIGLOBAL and no ISIN, though its prices, 385,29 on 24.12.2024, are UniGlobal Vorsorge's (2026-12-29).

Decided while building it, confirmed by the owner (2026-12-29): the contract's cash account is "UniProfiRente Verrechnungskonto", made by the import without statements. A fee is paid to the payee "Union Investment", an allowance comes from the "Zentrale Zulagenstelle für Altersvermögen". A booking is dated by the day of its price, not the later day Union books it. A payment in ("Kauf" without "aus Zulage"), which the paid-up contract no longer gets, is booked as a buy from the cash account alone, as the statement does not say who paid; the cash account then stays below 0,00 and is listed, rather than a paying account being guessed. The check pairs a booking with a trade of KMyMoney's of the same units up to 7 days after its price's day, by the money KMyMoney's transaction moved, as KMyMoney dated it by the day the money moved and booked the load apart. The units carried over are checked against the depot's on their day. Run over the owner's folder (2026-12-29): the sale of 0,024 units for the fee of 9,00 is imported, the depot holds 219,939 units on 31.12.2025, the cash account is at 0,00, and the check finds 22 bookings and holdings of 2022–2024 agreeing with KMyMoney and one differing, the fee of 2024.

### US-57 — Holdings with FIFO cost basis

**Done ✅** — As the owner, I want each security's quantity, cost basis and realized gains computed first in, first out, so the numbers match how gains are taxed.

**Acceptance criteria:** checked by automated tests, and by a run over the converted history and every depot imported.
- A buy, an allowance's buy or a lot from Bouvet's program opens a lot of its units, at a cost of the money paid with its charges. A sale takes its units from the security's oldest lots in its depot first; its realized gain is the money received, less charges, minus the cost of the units it takes.
- For any day, each security in each depot has its units, the cost basis of the units held and the gains realized so far, in the currency of the depot's cash account.
- A move of units that is not a trade, such as DNB's move of the funds to its nominee account in March 2025 (US-94), keeps their lots and costs.
- In a Minveo month that does not add up, a security's trades without units and the month's correction of its units count as one: the money paid less the money received is the cost of the units added or, where units were removed or none are left, a gain or loss realized that month. Units the history adds without a value come in at a cost of 0; those it removes without one go out first in, first out without proceeds. Such lots are marked as worked out.
- Where a notice prints the bank's own gain on a sale, as ING's notices do, the computed gain is compared with it; a difference is listed among the things to do with the sale, both gains and the difference.
- Run over the converted history and the imports: no depot sells more units than it holds; every depot emptied in 2025 holds no lots afterwards; the differences from ING's printed gains are listed.

**Notes:** First in, first out per security within each depot, never across depots, as German tax matches lots per depot; inside the aksjesparekonto a sale is not taxed, so its gains are information only. Cost and gains are in the currency of the depot's cash account, EUR for DiBa, Minveo and Union Investment, NOK for the ASK; a security's own currency is only that of its prices, and the reports convert into the reporting currency (US-53). Buy charges are in the cost, as for Minveo (US-82), sale charges reduce the proceeds. Where a notice prints the bank's own gain, as ING's "Veräußerungsgewinn/-verlust nach Differenzmethode", the computed gain is checked against it and a difference listed among the things to do. Gains in NOK for the German depots and the ASK's tax position belong to US-65 (owner, 2026-12-29). A Minveo month that does not add up (US-82) counts a security's trades without units and the month's correction of its units as one: the money paid less the money received is the cost of the units added, or, where units were removed or none are left, a gain or loss realized that month; units the history adds without a value come in at a cost of 0, and those it removes without one go out first in, first out without proceeds; such a lot is marked as worked out (owner, 2026-12-29).

Decided while building it, confirmed by the owner (2026-12-29): a buy of the history costs its value with the spending booked beside it, the load and the bank's fees; a sale of the history whose money reached an account brings its value less the bank's fees booked beside it ("Bankgebühren"), the taxes withheld aside, and one whose money reached none, as UniGlobal's yearly fee, paid the fee and brings its value; a trade of the history in another currency than the depot's takes the money on the account that paid or received it. Every addition or removal without a value is marked as worked out, DNB's rounding corrections and the units it takes for a fee too. A Minveo month whose trades without units change no units while units are still held realizes their money as a gain or loss that month; such a month is the statement Minveo's import counts its trades in, the first ending on or after their value day. ING's gain is compared to the cent. Run over the converted history and the imports (2026-12-29): no depot sells more units than it holds; DiBa's, Minveo's and the ASK's funds' lots are gone once emptied in 2025; 5 of ING's 6 sales of 2025 differ from the printed gain and are listed, most as ING counts funds bought before 2018 from their value on 31.12.2017.

### US-58 — Prices from statements

**Done ✅** — As the owner, I want prices printed on statements taken as prices, so values need no online source where a statement has them.

**Acceptance criteria:** checked by automated tests on the samples of the importers.
- A price printed for a security on a day is kept as its price that day: the month-end prices of Minveo's statements, the prices of the DNB fund statements and receipts, the market price of the VPS årsoppgave, the prices of Union Investment's Depotauszug, of ING's depot statements and of every trade notice.
- A price from the history is kept over one from a document for the same day; two documents for the same day keep the one read first.
- Each price shows where it came from.

**Notes:** Decided while building it, confirmed by the owner (2026-12-29): "read first" is the document filed first, so the price kept does not depend on the order the banks' documents are gone through; a price is of its currency, so prices of one day in two currencies, as ING prints a fund's in USD on a notice and in EUR on a depot statement, are both kept; a price names the document it came from, or none for the history, and is shown with it once a view of securities shows prices (US-61). Also kept, as a price printed on a day: the price of each booking of Union Investment's Abrechnung, those of the holdings on DNB's receipts and monthly statements, and documents' prices on days of the history the history has none for; not the prices of a cancelled ING order.

### US-59 — Prices on demand

**Done ✅** — As the owner, I want prices of listed securities fetched online when a view needs them and kept, so values between statements are current.

**Acceptance criteria:** checked by automated tests against a stand-in for the online source; the source itself by hand once.
- A security is found on Yahoo Finance by its ISIN, and the symbol found is kept with it.
- When a view needs a security's values, the days missing since its first unit was bought are fetched and kept, up to today for one still held and up to its sale for one sold; days already kept are not fetched again.
- A price from a document or from the history wins over one fetched for the same day; one entered by hand (US-60) gives way to a fetched one.
- A security the source does not find, or a fetch that fails, is listed among the things to do with the security and the reason; the view shows the values it has.

**Notes:** The full daily history of every security, sold ones included, not only today's price of the two still held (Bouvet and UniGlobal Vorsorge), so the graph (US-62) is exact (owner, 2026-12-29). A price from a statement or other bank document (US-58), or from the history, wins over one fetched online for the same day (owner, 2026-12-29). The prices come from Yahoo Finance, as in Ghostfolio and Portfolio Performance, whose default it is: it needs no account, finds every security the owner held by its ISIN alone, and gave DNB Bioteknologi's 126,2110 of 30.09.2025 exactly as DNB's receipt; its interface is unofficial, so a failing fetch is shown among the things to do rather than passed over (owner, 2026-12-29). Its history does not always reach back far enough, UniGlobal Vorsorge's only to 2018; a day it does not cover takes the prices of the documents and the history, and failing those one entered by hand (US-60).

Decided while building it, confirmed by the owner (2026-12-29): a security without an ISIN is looked up by KMyMoney's symbol where that is one, as 6 of the 10 securities of the history are. The first security Yahoo Finance's search gives is taken, so the iShares ETF is priced in GBP from London, and kept in GBP. The last week before today is fetched again at each look, as fund prices come late. A price of the history or a document for a day hides one fetched for that day, in whatever currency. A security Yahoo Finance does not find is looked for again at each look. Run over the converted history (2026-12-29): Carmignac, M&G, Allianz, iShares and the three DNB funds are found; Yahoo Finance has no history of Carmignac's and Allianz's listings; M&G's prices in KMyMoney are some 5.5 % above Yahoo Finance's; ADIG Fondiropa has no ISIN and is listed among the things to do, Bouvet and UniGlobal get theirs from their documents.

**Decisions:** US-59 → [ADR-0007](adr/0007-fly-io-stop-when-idle-sqlite.md)

### US-60 — Enter a price by hand

**Done ✅** — As the owner, I want to enter a price by hand as a last resort, so a security without any source still has a value.

**Acceptance criteria:** checked by automated tests.
- On a security's page the owner can enter a price for a day, in the security's currency, and change or remove it.
- A price entered by hand counts only where no document, the history or the online source has one for that day; it shows that it was entered by hand.

**Notes:** Decided while building it, confirmed by the owner (2026-12-29): a conversion from KMyMoney, which replaces all data (US-13), removes the prices entered by hand with their securities, as it does the fetched ones. A price is entered for a day up to today and above zero, always in the security's currency, which the form names. A held security's page fetches its missing prices as the table does (US-59); a sold one's fetches none, so it puts nothing among the things to do. A price changed to another day moves there, replacing one entered for that day. A single point is the decimals' ("126.2110"), but before exactly three digits ("1.234") it could be German grouping, and such a price is refused.

### US-61 — Table of all securities

**Done ✅** — As the owner, I want all securities, held and sold, in one table with quantity, cost basis, value and gains, so I see my investments at a glance.

**Acceptance criteria:** checked by automated tests; the layout on the phone by the owner.
- The table shows a row per security per depot, grouped under its depot: units, cost basis of the units held, value at the latest price with its date and source, unrealized gain, realized gain and distributions, in the depot's currency, with a total per depot and one over all depots in the reporting currency (US-53).
- Sold securities are hidden until a switch shows them, with 0 units, their realized gain and their distributions.
- On the phone a row shows the security, its value and its total gain; opening it shows the rest.
- The overview (US-70) lists each depot with the value of its securities, counted in net worth.

**Notes:** Adds the depots to the overview (US-70), with the current value of their securities, counted in the totals. A row per security per depot, grouped under its depot, as Portfolio Performance's statement of assets, with a total per depot and one over all in the reporting currency (US-53); columns: units, cost basis of the units held, value at the latest price with its date and whether it was read or fetched, unrealized gain, realized gain and distributions, each in the depot's currency. Sold securities are behind a switch, as closed accounts on the overview, showing their realized gain and distributions. On the phone: the security, its value and its total gain, the rest when a row is opened. The cash accounts' balances stay on the overview. The owner expects to change details once using it (owner, 2026-12-29).

Decided while building it, confirmed by the owner (2026-12-29): a depot's total counts its sold securities too, their realized gains and distributions, though they are hidden; the total over all depots converts every figure at the latest rate; a price in another currency than the depot's is converted at the rate of its day, and of a day with prices in two currencies the depot's is taken; a distribution in another currency takes the money that reached the accounts in the depot's currency, as the cost basis does for a trade; a security held without a price shows that it has none and counts 0 on the overview; on the overview a depot holding nothing counts as closed, one that never held a security is left out, a depot is ordered within its bank as any account and leads to the table of all securities; the overview fetches the prices of the securities held. The layout on the phone checked by the owner (2026-12-29).

### US-62 — Securities as a graph

**Done ✅** — As the owner, I want to switch the securities table to a graph of their values over time, so I see how my investments developed.

**Acceptance criteria:** checked by automated tests of the values drawn; the graph's look by the owner.
- The table switches to a graph of two lines over time: the value of the securities and their cost basis, all depots together in the reporting currency.
- Choosing a depot or a security narrows the graph to it.
- A range of 1 year, 5 years or all can be chosen.
- Each day's value uses that day's price, or the last one before it; a sold security counts until its sale.

**Notes:** Two lines over time, the securities' value and the money invested in them (their cost basis), as Ghostfolio and Portfolio Performance draw them; all depots together in the reporting currency by default, narrowed to a depot or a security chosen in the table; a range of 1 year, 5 years or all, as the category trends (US-52); daily values from the prices of US-59, so a sold security counts until its sale (owner, 2026-12-29).

Decided while building it, confirmed by the owner (2026-12-29): the depot or security is chosen above the graph rather than in the table, a security within its depot; a security held before it has any price counts at its cost until its first; each day is converted at its own rate, today at the latest kept, and a day without the rate of a currency leaves its securities out and names the currency; the graph opens on all years, with a point for every day. The graph's look checked by the owner (2026-12-30).

### US-65 — Tax figures

**Backlog ⏳** — As the owner, I want tax figures such as the skjermingsfradrag computed, so I need not work them out myself.

### US-69 — Holdings in the beancount export

**Done ✅** — As the owner, I want my securities in the backup's beancount file with units, cost and prices, so fava shows holdings, value and gains without the app.

**Acceptance criteria:** checked by automated tests; the export opened in fava by the owner.
- Each depot is an account of the beancount file booked first in, first out, holding its securities as commodities named by their ISIN, with the security's name as metadata.
- A buy adds the units at their cost, a sale reduces them at the cost of the lots it takes, with its realized gain booked to an income account; the units and cost of each depot match the app's on every day (US-57).
- Every price the app holds is a price entry of the file.
- fava shows each depot's holdings, value and gains, and the file passes bean-check.

**Notes:** Split off from US-9, which exports securities only as money paid and received (owner, 2026-12-18). Lots are booked first in, first out as in US-57; prices come from US-58–US-60. Decided while building it, confirmed by the owner (2026-12-30): the gains realized go to one income account, Einnahmen:Realisierte-Gewinne, for all depots; each lot is named, Los 1, Los 2 and so on, so a sale takes exactly the lots the app takes, and a lot sold in part is taken whole and added again with what is left of it; the charges KMyMoney booked beside a trade, as an Ausgabeaufschlag or a sale's bank fees, are in its cost or in what the sale brought, as the app counts them, and no longer spending as well; a security without an ISIN is named by its symbol, else by its name in capitals; a price that does not end within twelve decimal places is rounded to them; in a month of Minveo's that does not add up, the money of its trades without units waits on the depot until the month's units come, and its gain is booked then; several trades of one security on one day bring their units with the last of them, the others' money on the depot until then; while such a month of a security is under way, the gain of any sale of it is booked at its end, its money on the depot until then; a security priced in another currency than its depot's also has each price in the depot's currency, at the day's rates the app keeps, as beancount values a security only in the currency of its cost. Run over the owner's KMyMoney file and the depot documents of Minveo, ING DiBa and DNB (2026-12-30): bean-check accepts the file; each depot's units and cost are the app's on each of the 788 days with a trade; the gains realized add up to the app's to the cent; no money is left on a depot. Fixed after a review (2026-12-30): a trade whose money a statement books on another day than the trade is two entries, its units and gain on the trade's day as the holdings have them, its money on its own day, through the money in transit, so beancount accepts a sale between the two and the day's money on the depot nets out; a trade paid from an account in another currency than its depot's has the money paid priced at the units' cost, so it balances. Run again over the owner's data: bean-check accepts the file, and the units and cost are the app's on each of the 440 days with a trade; neither case occurs in it, so the file is as before. Since a refactor (2026-12-30), the export has its rates from the app's rates session as the views do: a rate not kept yet is fetched and then kept, so a price's line in the depot's currency is no longer left out for want of one.

### US-82 — Import Minveo statements

**Done ✅** — As the owner, I want the Minveo depot's history from 2020 to its closing in 2025 imported from its monthly statements, so the robo-advisor's trades, fees and return are in the ledger and not only the money paid in and out.

**Acceptance criteria:** checked by automated tests on samples made from the owner's real documents, with names, account numbers and amounts replaced, at least a statement, one notice of each kind, an "Abgeschlossene Geschäfte" and a zip; and by a run over the owner's Minveo folder, zips included.
- The bookings of each monthly statement are imported on the depot's cash account (ADR-0013), and its statements are checked for completeness and continuity like those of any account (US-31, US-32).
- A buy or a sale is one trade: the money booked on the cash account, with the bank's charges in it, and the security and its units on the depot. It is not a transfer, has no category and never goes to the review list.
- A trade's units come from the best source there is: its trade notice; else a lot in "Abgeschlossene Geschäfte" of the same security and buy or sell date; else the month's change in the security's units on the statements, when it is the security's only trade that month; else that change shared among the month's trades of the security by their amounts, marked as worked out, not read.
- The trades of each month add up exactly to the change in each security's units between the two month ends. A month that does not is listed among the things to do as an unreconciled statement (US-34), with the security and the difference; its money is booked all the same, the trades whose units are not known without units, until a notice explains them.
- A security is known by its ISIN and found on the bookings by its WKN; its name is that on the latest statement, so a renamed fund stays one security, and one the history already has by its ISIN or symbol is the same.
- A trade's amount is in the cash account's currency (EUR); a security keeps its own currency for its prices. The price of each security on each statement's month end is kept as its price that day.
- Every other booking is a leg on the cash account, its payee and category worked out as for any account: savings plan debits and payouts, Minveo's fees, DAB's charges, tax credits, the trailer commission. A distribution also names its security, as a trade with no units.
- KMyMoney's transactions of the Minveo account are not taken over, nor its gain at closing, but on the days no statement covers, as in June 2021, whose statement is a failed download: one booking then makes up the difference between the statements before and after; the account itself is, without transactions, and becomes the cash account. Its transfers' other legs, on the reference accounts up to 31.12.2024, are open transfers to it and are matched with the imported legs as legs of statements are (US-44), or proposed for the owner to confirm where more than one fits (US-45); from 2025 the imported legs replace the derived ones (US-80), and the account is no longer one without imported statements. Closed on the day the owner sets on its page, it books the leg of a transfer after its last statement, up to that day, derived from the other account's statement, as any account closed so does.
- The cash account is on the overview, its balance in net worth; its page shows each buy and sale with its security and units and each distribution with its security. The depot stays hidden until US-61.
- Run over the owner's folder: the 58 statements are imported, complete, and continuous but for June 2021's; every month's money adds up; after the payout of 29.05.2025 the cash account is at 0.00 and the depot holds no units; every deposit and payout is matched with its reference account's leg, or proposed where two of KMyMoney's legs fit it.

**Decisions:** US-82 → [ADR-0013](adr/0013-a-depots-money-is-an-account-of-its-own.md), [ADR-0010](adr/0010-transfers-own-a-legs-status.md) (addendum)

**Notes:** The owner's folder holds a "Vermögensübersicht" for every month from July 2020 to May 2025: a statement of the depot's cash account (Verrechnungskonto, with its own IBAN), with opening balance and every booking (buys, sells, distributions, deposits, Minveo's fee, DAB's charges), and the units and prices of every security at the month end. The units of each trade are in trade notices only for 2020–2021 and May 2024–May 2025; otherwise they come from the month-end differences, and from "Abgeschlossene Geschäfte" for 2023 and 2024. The documents are filed by US-85, together with this story. A single exception to the cutover: these statements replace KMyMoney's Minveo history (deposits, payouts and the gain at closing) and the derived legs of US-80 (owner, 2026-12-20). Refined (owner, 2026-12-26): units as well as money, so the month-end holdings are used now rather than read again later; a separate cash account and depot, as KMyMoney, GnuCash, Beancount and Portfolio Performance model a depot (ADR-0013); the charges in a trade's cost, as German tax counts them; KMyMoney's Minveo history ignored entirely, everything taken from the documents, as an earlier analysis showed it possible. Prices from the other depots' statements stay with US-58. Decided by the owner while it was built (2026-12-26): the statement of June 2021 cannot be had again and is worked around; a month whose trades of a fund do not add up, as the round trips of 2022 without notices, has its money booked and is listed until a notice explains it; the payout of 806,44 on 02.06.2025, booked on N26 after Minveo's last statement, is derived and the account ends at 0,00; first by keeping the account one without imported statements, then, as that read wrong for an account whose statements are imported, by closing it on 02.06.2025 instead (owner, 2026-12-26): any account the owner sets a closing date for is closed, and books the legs of its transfers after its last statement up to it; taking the date away opens it again, unless KMyMoney had it closed. Decided while building it, confirmed by the owner (2026-12-26): the month of a statement missing between two is made up by one booking on its last day, the difference between the balances, which is neither income nor spending and goes when the statement is uploaded; KMyMoney's transactions of the account give way only on the days a statement covers, so those of June 2021 stay; the units are not checked for the month after a missing statement, and the depot is set to what the statement says, as the units bought and sold that month are not known, the continuity break listing the month instead; a month that does not add up is booked anyway, its trades without units, and units added or removed on its last day make the depot hold what the statement says; the depot starts empty, so the first month is checked like any; a lot in "Abgeschlossene Geschäfte" is matched by its security and sell date only, as DAB prints an average buy date, and only for the security's single sale that day; a report printed twice, as DAB's tax-optimized copies are, counts once; the units of the tax-optimization sales come from their tax credit's booking, after the lots; units shared among a month's trades are whole units where the change is; a security without an ISIN on any statement or notice is known by its WKN; a security's month-end price from the statement is kept unless the history has one that day; a distribution is income, categorized and reviewed as any booking, naming its security; the payee of a trade or distribution is the security, without its WKN. Run over the owner's folder (2026-12-26): 58 statements imported, every month adding up; the cash account at 806,44 after 29.05.2025 and, closed on 02.06.2025, at 0,00 after the derived payout; the depot holding no units at the end; 227 trades with units from their notice, 19 from a lot, 7 from a tax credit, 88 from the month's change and 121 shared; 18 months of a security listed, each a fund bought and sold within the month without notices, with 68 trades without units; every deposit and payout matched but the two of 500,00 on 07.09.2020, only proposed, as each could be either of KMyMoney's two that day. The criteria were changed to what was built (owner, 2026-12-26): 58 statements, as June 2021's is a failed download; months that do not add up booked, not held back; KMyMoney's June 2021 transactions kept, under the booking making up the missing statement; the two deposits of 07.09.2020 proposed, for the owner to confirm, a leg of KMyMoney's opened to matching being one the owner may join, after which the other matches by itself.

### US-93 — Import ING DiBa's depot notices

**Done ✅** — As the owner, I want the DiBa depot's trades and distributions from 2025 up to its closing imported from ING's notices, so its sales and gains are in the ledger and it no longer holds the units of 31.12.2024.

**Acceptance criteria:** checked by automated tests on samples made from the owner's real documents, with names, account numbers and amounts replaced, at least a buy and a sale notice, an Ertragsabrechnung and a Depotauszug; and by a run over the owner's DiBa folder.
- Each trade notice of 2025 is imported: a trade with the security and its units on the DiBa depot and its "Endbetrag", with the commission in it, on Diba Extra, on its day of execution. A trade notice is imported only once.
- Each Ertragsabrechnung of 2025 is a distribution of its security with its money on Diba Extra, income categorized as any booking.
- The units of each Depotauszug of 2025 must match the depot's on the day it is "per", as the one dated 23.04.2025 is per 31.03.2025; otherwise the depot is listed among the things to do with the security and the difference.
- Diba Extra stays an account without imported statements: its transfers stay derived (US-80) and the trades and distributions are booked beside them.
- Run over the owner's folder: every 2025 buy and sale and every 2025 distribution is imported; the depot holds the units of the Depotauszug per 31.03.2025 on that day, and none after the sale of 21.05.2025 notified on 22.05.2025.

**Notes:** Added while refining step 4 (owner, 2026-12-29): the history from KMyMoney ends on 31.12.2024, but in 2025 the savings plan bought the iShares ETF every month until May, and every security was sold between 21.03.2025 and 22.05.2025. The owner's folder holds every 2025 trade notice ("Abrechnung"), distribution notice ("Ertragsabrechnung") and depot statement ("Depotauszug"), filed by US-84. Modelled as the Minveo depot (US-82, ADR-0013). Its cash account is Diba Extra, the Extra-Konto 5540107700, which paid for the savings plan and received the sales. Its last statement, of 2025, exists only on paper, and reading one statement by OCR is not worth it, so as a workaround a trade's money is taken from its notice, the "Endbetrag" with the commission in it, and a distribution's from its Ertragsabrechnung; Diba Extra stays an account without imported statements, its transfers derived (US-80), the trades booked beside them (owner, 2026-12-29).

Decided while building it, confirmed by the owner (2026-12-29): a notice of income of nothing books nothing, as the four Ertragsabrechnungen of 2025 are each a Vorabpauschale of 0,00; income paid out is a distribution whose payee is its security, while a buy or sale has no payee, as DNB's have none. A trade is booked once per order, however many copies of its notice there are, and not at all once a cancellation ("Storno der Ordernummer …") takes its order back. Diba Extra is found by the IBAN the notices print and becomes the depot's cash account. The year-end Depotauszug per 31.12.2024 is checked too, against KMyMoney's units; a security the depot holds that a Depotauszug does not list is listed with none printed. The prices the notices print are left to US-58. Run over the owner's folder (2026-12-29): the five savings plan buys and six sales of 2025 are booked, their Endbetrag on Diba Extra; the Depotauszüge per 31.12.2024 and 31.03.2025 agree with the depot, and nothing is listed; the depot holds no units after the sale of 21.05.2025; no distribution is booked, as none of 2025 paid anything.

### US-94 — Import DNB's fund statements

**Done ✅** — As the owner, I want the funds of the DNB aksjesparekonto imported from DNB's monthly fund statements of 2025, until they were sold, so their trades are in the ledger and the depot no longer holds the units of 31.12.2024.

**Acceptance criteria:** checked by automated tests on samples made from the owner's real documents, with names, account numbers and amounts replaced, at least a monthly fund statement, a receipt of a buy and one of a sale, and a dividend payslip; and by a run over the owner's DNB folder.
- The transactions of the monthly fund statements of 2025 and of each receipt ("Kvittering fond") are imported on the ASK's depot with their units, price and amount; a transaction on both a statement and a receipt is booked once. A savings plan buy has its money on 1260.45.16860, which paid for it.
- The moves of 05.03.2025 and 06.03.2025 to DNB's nominee account are not trades: the depot keeps its units and lots.
- A redemption cancelled on the same receipt, as on 24.06.2025, is not booked.
- 8806449 is the ASK's cash account from 09.03.2025, an account without imported statements: the money of a sale comes from its receipt, a dividend's from DNB's payslip (US-55), and its transfers are derived from the other accounts' statements (US-80).
- The units held after a buy, as its receipt states, and those of the half-year report of 30.06.2025 must match the depot's; the cash account must stand at 2.734,00 on 30.06.2025 and 514,50 on 31.12.2025. Anything that does not match is listed among the things to do.
- Run over the owner's folder: DNB Teknologi is sold on 03.07.2025, Storebrand Global Indeks on 07.07.2025 and DNB Bioteknologi on 30.09.2025, each with all its units; the depot holds only Bouvet afterwards; the withdrawals of 166.402,00 and 87.701,92 are matched with their legs on 1227.08.00643.

**Notes:** Added while refining step 4 (owner, 2026-12-29): DNB Teknologi, DNB Bioteknologi and Storebrand Global Indeks were bought by the savings plan in 2025, paid from 1260.45.16860 ("Fondshandel"), and sold, DNB Teknologi on 03.07.2025, Storebrand Global Indeks on 07.07.2025 and DNB Bioteknologi, after two more buys, on 30.09.2025; the money went to DNB accounts and into the loan for the flat (owner, 2026-12-29). On 09.03.2025 DNB moved its fund customers to a new platform ("Infomelding" of 09.01.2025): the units went to a shared nominee account, which the March statement shows as "Overf. Konto Ut" and "Overf. Depot Ut" though they stayed the owner's, the ASK's money moved to an account in the bank's name, 8806449, and 1260.45.16860 became an ordinary current account. From then on DNB sends no monthly statement ("Beholdningsoversikt") but a receipt ("Kvittering fond") for every trade, with its units, price and amount and, for a buy, the units held after it; the owner downloaded them all (2026-12-29). Read in sequence, they give every fund's units without a gap: each chain ends with the sale of all units held, and agrees with the half-year report of 30.06.2025 ("Halvårsrapport ASK"). A redemption of 24.06.2025 for the platform fee is cancelled on the same receipt. The ASK's money adds up too: 529,00 moved in from 1260.45.16860 on 10.03.2025, Bouvet's dividends (2.205,00 in May, 514,50 in November) and the sales came in, 166.402,00 on 22.07.2025 and 87.701,92 on 02.10.2025 went out to 1227.08.00643, leaving the 514,50 the årsoppgave 2025 states as its cash on 31.12.2025, and the 2.734,00 the half-year report states for 30.06.2025. 8806449 is the ASK's cash account from 09.03.2025, as 1260.45.16860 was before (ADR-0013); it has no statements, so as for Diba Extra (US-93) the money of a sale comes from its receipt and that of a dividend from its payslip, its transfers are derived from the other accounts' statements (US-80), and its balance is checked against the 2.734,00 and 514,50 DNB states; the buys from April on stay on 1260.45.16860, which paid for them (owner, 2026-12-29). The whole ASK is one depot, KMyMoney's "DNB Aksjer Norge ASK", holding Bouvet's shares (US-55) and the funds, as DNB's tax reports count it as one with one entry value, tax shield and cash part, though the shares are on the VPS account and the funds in DNB's fund register (owner, 2026-12-29). A story of its own rather than part of US-55: the documents differ, and Bouvet's shares in the same aksjesparekonto are still held.

Decided while building it, confirmed by the owner (2026-12-29): the sale receipts name no account, so the ledger makes 8806449 itself once a document names it (the dividend payslip, the ASK's half-year or year-end report), as "DNB Aksjesparekonto", an account without imported statements and the cash account of the ASK's depot. A buy is the savings plan's debit of its amount on 1260.45.16860 up to seven days before its "Kursdato", one naming the fund taken first; it is dated as the debit is, while its units count from its "Kursdato" when they are checked. A sale is booked on its "Kursdato". The dividends stay with US-55, so until then the cash account stands at 529,00 on 30.06.2025 and at -2.205,00 on 31.12.2025, and both are listed, as is the year-end report's holding of Bouvet. A receipt's units that differ from the depot's by no more than 0,0001, DNB's rounding, are made up on its day, so the depot holds what DNB's register says; KMyMoney's units of 2024 and DNB's own receipts needed that six times. Only larger differences are listed. The monthly statements' units are not checked, as March's shows none after the move. The prices the documents print are kept as the day's prices, as DNB's own, kept anew from its documents at each change apart from those of Minveo's statements, whose import takes out only the prices of the securities it books. The 529,00 of 10.03.2025 and the withdrawals are transfers to 8806449 once the owner sets them so; the second withdrawal then follows the first by its payee. A redemption for the platform fee that is not cancelled would remove its units without money. A buy whose debit is not found, as before its statement is uploaded, and a sale before a document names the cash account are booked without money and not listed; they get it once the statement or the document is there. A trade printed on several documents is booked as often as the one printing it most often has it, so two equal buys of a fund on one day on two receipts would count once. 8806449 becomes the depot's cash account only if the depot has none. Run over the owner's folder (2026-12-29): every buy of 2025 is booked on its debit of 1260.45.16860; DNB Teknologi is sold on 03.07.2025 with 15,2468 units, Storebrand Global Indeks on 07.07.2025 with 38,5755 and DNB Bioteknologi on 30.09.2025 with 694,6929; the depot holds only Bouvet's 735 shares afterwards; the withdrawals are matched with their legs on 1227.08.00643. Listed: the cash of 30.06.2025 and 31.12.2025 and the 1.260 shares of Bouvet on 31.12.2025, all three waiting for US-55.
