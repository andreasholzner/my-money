# PROTOTYPE: Sure against the ledger-app checklist

Throwaway. Checks Sure against `docs/prototypes/ledger-app-checklist.md`, the same way as the Wealthfolio prototype (branch `prototype/wealthfolio`).

- **Version tested:** Sure 2026.12.9 (Docker image `ghcr.io/we-promise/sure:2026.12.9`, released 2026-12-10), self-hosted, with web, worker (Sidekiq), Postgres 16 and Redis 7. Exchange rates come from Frankfurter (ECB) and securities prices from Yahoo. Tested 2026-12-16.
- **Data:** the same dummy data as the Wealthfolio prototype: same generator, same random seed, same payees, amounts and dates. Two current accounts (DNB Brukskonto in NOK, N26 Girokonto in EUR) cover Jan 2022 to Nov 2026, with 1,393 cash transactions and 75 splits. There are 20 NOK→EUR transfers and 1 EUR→NOK transfer. Two securities accounts hold Equinor (NOK), a made-up NOK fund with manual prices, and SAP (EUR), all bought and fully sold. Transactions after 2026-10-31 were sent without a category. Account balances came out identical to Wealthfolio's, e.g. DNB on 2024-06-30 is NOK 595,981.90 in both.
- **Run it:** `sudo ./reset.sh` (needs docker, node ≥ 22, openssl), then open http://localhost:3000 and log in as `proto@example.com` / `prototype1`. `setup.rb` creates what the API cannot create: the user, an API key and the four accounts. `seed.mjs` does the rest through the public API.

## Verdict

**Sure passes all three gate checks, though check 3 is weaker than in Wealthfolio.** It meets 4, 5, 6, 7, 9 and 10, and point 4 better than Wealthfolio. On 6 and 7 it is clearly ahead: statement reconciliation and TOTP are built in. It is weak on 8: heavy, with a slow cold start. Securities are thinner than in Wealthfolio: sold positions show only as realized gains, and the market-data path was fragile in the test.

| # | Check | Result |
|---|---|---|
| 1 | Looking back at spending (phone + desktop) | ✅ Pass (yearly category trend is a preview feature) |
| 2 | Categorizing in the UI, to-review list | ✅ Pass |
| 3 | Securities in NOK and EUR, incl. sold | ⚠️ Pass, but thinner than Wealthfolio |
| 4 | One set of categories, switchable reporting currency, transfer as one | ✅ Pass |
| 5 | Programmatic import incl. splits and payees | ✅ Pass, with gaps |
| 6 | Reconciliation: balance on a date | ✅ Pass, statement reconciliation built in |
| 7 | Login with TOTP | ✅ Built in (TOTP and passkeys) |
| 8 | Hosting: stop when idle, cold start, cost | ⚠️ Possible but poor fit |
| 9 | Backup and restore | ✅ Pass |
| 10 | Budgets | ✅ Exist |

## Details

### 1. Looking back at spending ✅
- **Reports** has Monthly / Quarterly / Yearly / Last 6 or 12 months / All time / Custom range views. Each shows totals, a month-by-month table, income and expenses per category and subcategory, a treemap, net worth and investment performance (`01`). Category rows open the filtered transaction list.
- Per-category totals by month or year over the whole history appear as a line chart under **Category trends** (`02`). It is a **preview feature**, enabled per user in Settings → Preferences.
- 2025 in the report: income NOK 681,209, expenses NOK 367,171, groceries NOK 81,439. Wealthfolio gave 681,189, 367,260 and 81,472 for the same data; the small differences come from the exchange rates.
- The phone gets the same web pages, responsive, with a bottom tab bar (`03`). The native Flutter app shows only accounts and balances.
- By default, transfers to an investment account count as an **expense** ("Investment Contributions"); March 2022 shows −37,904 net because of a 60,000 transfer. A family setting turns this off.

### 2. Categorizing in the UI ✅
- On the phone: tap the transaction, and an edit sheet opens. Open the category dropdown, which has a search field, and pick a category; it saves at once (`04`, `05`). That is three taps plus scrolling or typing.
- The **Uncategorized** filter is the to-review list. A second filter lists transactions categorized automatically.
- **Automatic categorization from history:** Sure learns categories with a local Bayes classifier, without AI. It categorized 21 of the 22 new transactions by itself. Most were right, but all three "Coop Extra" purchases became *Home goods* instead of *Groceries*: the past splits had taught it the wrong category.
- **Splits** work on the phone (`06`), but the entry point is the last item of the category dropdown, under all categories; searching the dropdown does not find it.
- Rules (merchant/name → category) exist and can run as transactions are edited.

### 3. Securities ⚠️
- Equinor (Oslo, NOK) and SAP (Xetra, EUR) come with Yahoo prices; the fund has manual prices via `POST /security_prices`. Holdings are computed from the trades, with quantity, average cost and value per day.
- Each investment account has a value-over-time chart (`10`), and a trade shows its unrealized gain.
- **Sold positions disappear** from the holdings list and from the Portfolio page (preview). They remain only in Reports → Investment Performance → *Realized gains* per sale: Equinor −3,808, fund +8,525, SAP +38,326 NOK, 43,043 NOK in total (`11`). The first two match Wealthfolio exactly; SAP is converted to NOK. There is no page with the price history of a sold security.
- **Fragile market data in this test:** each API write starts an account sync, about 740 syncs during seeding, and Yahoo began to rate-limit them. Effects we saw:
  - "EQNR|XOSL" resolved **silently** to the NYSE listing (USD), and with it SAP to XNYS. Sure's own ids are `EQNR.OL|OSL` and `SAP.DE|XETR`.
  - SAP.DE stayed "resolution pending" without prices for over an hour after seeding, because Yahoo kept answering "rate limit exceeded" to this machine.
  - The cash and realized figures are still right. In normal use, with a few writes a month, this is much less likely. Wealthfolio, on the same machine and with the same Yahoo, had no such problem.

### 4. Categories and reporting currency ✅
- **One set of categories** serves all accounts and currencies.
- **Reporting currency** is the family currency in Settings. Switching NOK→EUR changed all reports and the sidebar at once: 2025 expenses became €31,329.
- **Historical rates:** reports convert **each transaction at its own day's rate** (`ExchangeRate.rate_sql … on: entry date`). This is what the checklist asks for, and it is better than Wealthfolio's one rate per report.
- **NOK→EUR transfer as one:** once matched, it shows as **one row**, "Transfer • DNB Brukskonto → N26 Girokonto" (`09`), and is left out of income and expenses. Getting there:
  - Neither the API nor the automatic matcher links a transfer between two currencies on manually maintained accounts. Each leg shows a "Transfer?" hint, and a dialog matches it in two clicks (`07`).
  - After one confirmed match, the next sync proposed the other 19 NOK→EUR pairs as "Match?". They are confirmed one by one or in bulk on Settings → Auto Matches (`08`). The single EUR→NOK pair, going the other way, had to be matched by hand.
  - Until confirmed, the legs count as income and expense. The 2025 report showed +40,000 NOK on each side.

### 5. Programmatic import ✅ (with gaps)
- The **public, documented REST API** (OpenAPI, `X-Api-Key`, no rate limit when self-hosted) creates transactions with category, merchant (= payee), currency and notes, plus splits, categories, trades (buy/sell/dividend), transfers into an investment account, and manual prices.
- **Idempotency:** `source` + `external_id` on a transaction makes repeated imports safe. Identical real transactions on one day stay apart if each has its own id, e.g. statement + line.
- **Gaps:**
  - The API cannot create accounts, nor a transfer between two cash accounts.
  - Merchants are created only by uploading a CSV.
  - There is no bulk endpoint, so 1,393 transactions took 200–214 s at 8 in parallel. Every write starts an account sync, and balances are stale until the syncs settle.
  - A transaction sent **without `currency` is booked in the family currency (NOK) even on the EUR account**. Our first run made exactly this mistake, and N26 showed −€14,503 instead of €307.03.
- The API also has CSV import, import sessions and a statement upload.

### 6. Reconciliation ✅
- `GET /api/v1/balances?account_id=…&start_date=…&end_date=…` gives the balance on any date: DNB on 2024-06-30 is NOK 595,981.90, the same as Wealthfolio.
- **Statement Vault** (`12`): upload the statement (PDF/CSV/XLSX) to its account. Sure reads the period, and the opening/closing balance when it can, or you enter them. It then checks opening, closing and the period's movement against the ledger and shows *Matched* or *Mismatched* with the difference. In the test, a deliberately wrong opening balance gave "mismatched, difference 5,579.05", while the closing balance matched.
- A coverage grid per account shows which months have a statement and which are *Missing*. This is close to the glossary's *Reconciliation* and *Statement archive*.
- Transactions in manually maintained accounts also carry a reconciled status.

### 7. Login with TOTP ✅
- Built in: email + password with **TOTP (ROTP) and WebAuthn passkeys** as a second factor, plus optional OIDC. No extra service is needed.

### 8. Hosting ⚠️
- Four processes: **web (Rails/Puma) ~420–550 MB, worker (Sidekiq) ~400–520 MB, Postgres ~30–110 MB, Redis ~10 MB**, about 1–1.2 GB RAM in total. The image is 1.48 GB.
- **Cold start: 19 s** from `docker compose start` to healthy, then 0.9 s for the first page and API call. Wealthfolio took 0.4 s.
- Scale-to-zero is possible only with all four processes in one machine (or managed Postgres/Redis elsewhere), a 20+ s wake-up and a process supervisor. Scheduled jobs (hourly syncs, nightly cleanup and insights) only run while it is up.
- **Cost (Fly.io list prices, 2026-12, iad):**
  - Always on, it needs at least a 1 GB `shared-cpu-1x` ($6.70/month), realistically 2 GB.
  - Stopped, you pay only for storage, below $0.50/month.
  - Managed Postgres would cost extra.

### 9. Backup and restore ✅
- `bin/sure-backup`, run as a compose service, writes a bundle: `pg_dump`, uploaded files, `.env`/compose, a manifest, checksums and `restore.sh`. It runs on a schedule with pruning, and an optional rclone service makes off-site copies, so ownCloud could be the target. Creating one took 2 s (1.5 MB).
- **Restore tested:** delete a transaction, stop web/worker, `backup restore latest --yes` (9 s), start: all 1,605 entries were back.
- **Open-format export** (API or UI): a zip with accounts, transactions (with category), trades, categories, merchants and rules as CSV, plus everything as NDJSON.

### 10. Budgets ✅
- Monthly budgets per category with budget performance in reports. Not tried beyond that.

## Other observations
- It feels like a household-finance app first: transactions, categories, cash flow and statements are the centre, and investments are one account type among others.
- The desktop layout at 1440 px is crowded. A fixed AI panel ("Enable AI Chats") takes the right third of the screen when no AI is configured.
- Development is very active (several releases a week, "almost 600 PRs" in the last release). Several useful features are previews: category trends, portfolio, bills, plan.

Screenshots: `screenshots/` (the numbers in brackets above). `03`–`06` put phone screens side by side.
