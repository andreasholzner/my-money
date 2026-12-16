# PROTOTYPE: Wealthfolio against the ledger-app checklist

Throwaway. Checks Wealthfolio against `docs/prototypes/ledger-app-checklist.md`; the Sure prototype comes next, and an ADR that settles ADR-0003 will follow both.

- **Version tested:** Wealthfolio 3.13.1 (Docker image `wealthfolio/wealthfolio:3.13.1`, released 2026-11-19), web/server mode, password login. Tested 2026-12-16.
- **Data:** dummy data only, from `seed.mjs`. The NOK current account "DNB Brukskonto" and the EUR current account "N26 Girokonto" cover Jan 2022 to Nov 2026, with 1,393 cash transactions and recurring payees. There are 75 split transactions, 17 NOK→EUR transfers and one EUR→NOK transfer. Two securities accounts, one NOK and one EUR, hold Equinor (NOK, Yahoo prices), a made-up Norwegian fund (NOK, manual prices) and SAP (EUR, Yahoo prices). All three were bought and fully sold before today. Transactions after 2026-10-31 are left uncategorized.
- **Run it:** `sudo ./reset.sh` (needs docker, node ≥ 22, argon2, openssl), then open http://localhost:8088 and log in with password `prototype`.

## Verdict

**Wealthfolio passes all three gate checks.** Of the other points it fully meets 5, 6, 8, 9 and 10. It only partly meets 4: the reports use one exchange rate per period, and a transfer shows as two linked rows. It fails 7: there is no built-in TOTP. The spending module is no afterthought. On both phone and desktop it does what we need for looking back at spending and for categorizing.

| # | Check | Result |
|---|---|---|
| 1 | Looking back at spending (phone + desktop) | ✅ Pass |
| 2 | Categorizing in the UI, to-review list | ✅ Pass |
| 3 | Securities in NOK and EUR, incl. sold | ✅ Pass |
| 4 | One set of categories, switchable reporting currency, transfer as one | ⚠️ Partial |
| 5 | Programmatic import incl. splits and payees | ✅ Pass (unofficial API) |
| 6 | Reconciliation: balance on a date | ✅ Pass |
| 7 | Login with TOTP | ❌ Not built in; needs an OIDC provider |
| 8 | Hosting: stop when idle, cold start, cost | ✅ Pass |
| 9 | Backup and restore | ✅ Pass |
| 10 | Budgets | ✅ Exist |

## Details

### 1. Looking back at spending ✅
- Spending → **Where I am** has totals per period: spent, income, net cash flow, share per category, and a Sankey of income → needs/wants → categories (`01`).
- **What changed** has a trend sparkline per category and a table comparing the period with the prior period. Clicking a category opens a drawer with its subcategory mix and transactions, and **Open in Transactions** opens the filtered list (`03`, `04`).
- Period: 1W/This month/3M/6M/YTD/1Y, a month or year picker and custom dates (`04`). It has no chart of one category over several years, e.g. groceries per year 2022–2026. You compare one period against the one before it.
- On the phone the same screens are laid out for the phone, with a bottom tab bar (`05`).

### 2. Categorizing in the UI ✅
- On the phone: in the transaction list, tap **Categorize** on a row, then tap a category in the sheet that opens. That is two taps (`07`). Each row's ⋯ menu offers Edit, **Split transaction**, Make it a transfer and Delete. The split sheet supports several lines, notes and "distribute evenly" (`08`).
- The to-review list is Status = Uncategorized (or Needs review), on the phone too (`06`).
- Rules match on payee text and can be re-run over history. There are also AI suggestions, which are optional and not tested.

### 3. Securities ✅
- Prices for Equinor (Oslo, NOK) and SAP (Xetra, EUR) came from Yahoo automatically, from 2022 on. Yahoo has no usable prices for Norwegian mutual funds, so the fund uses manual prices. They can go in through the API (`PUT /market-data/quotes/{asset}`) or a quotes CSV import.
- Holdings → **Closed** lists every fully sold position with cost basis, sale proceeds and realized P&L in its own currency (`09`). The asset page has a price chart over all of history, plus realized P&L, income and total return (`10`).
- Each account has a value-over-time chart with net deposits, TWR, IRR and max drawdown (`11`). The cost-basis method is selectable: FIFO, average, LIFO or HIFO.

### 4. Categories and reporting currency ⚠️
- ✅ **One set of categories** serves all accounts and currencies. The NOK and the EUR account use the same categories.
- ✅ **Switching the reporting currency** means changing the base currency in Settings. Spending reports follow it at once: a 2025 report came out as NOK 367,260 spent, or EUR 31,105 after the switch. It is a setting, not a toggle on the report. Rates come from Yahoo every day, EUR/NOK from 2021 on.
- ⚠️ **Historical rates only in the transaction list.** Reports (insights, analytics, budget) convert with **one rate per report, the rate on the period's last day**. The transaction list converts each row at its own date's rate. Wealthfolio does this on purpose (`crates/spending/src/fx.rs`). For a month or a year the difference is small. For 2022–2025 N26 spending of EUR 12,048, the report showed NOK 142,249 at the 2025-12-31 rate. The sum at each transaction's date is NOK 135,856, so the report is **4.7% higher**.
- ⚠️ **NOK→EUR transfer**: it is stored as a linked pair, TRANSFER_OUT and TRANSFER_IN with a shared group id. The transaction list shows it as **two rows**, both marked *Neutral* (`12`). It is correctly left out of spending and income. A transfer to the securities account counts as *Saving*.

### 5. Programmatic import ✅ (unofficial API)
- `seed.mjs` pushes everything through the HTTP API the web UI itself uses: accounts, bulk activities (400 per request), category assignments (up to 1,000 per request), splits (one request per transaction), transfer pairs, trades and manual prices. Seeding takes about one second.
- **There is no payee field.** The payee goes into the free-text *notes*, which search and rules match against.
- **Deduplication:** a second identical transaction (same account, date, amount and notes) is rejected with 409 `DUPLICATE_ACTIVITY`. That would wrongly reject two identical real transactions on one day. An importer can pass its own `idempotencyKey`, e.g. statement + line, and then repeated imports are idempotent and identical lines are kept apart (tested).
- **Risk:** the REST API has no version and no documentation; Wealthfolio's own e2e tests use it. The project releases often (3.12 → 3.13.1 within three weeks in Nov 2026), so we would pin the version and keep the importer's API calls in one small module. Alternatives are CSV import, or MCP with scoped API tokens, which is documented and includes CSV import tools.

### 6. Reconciliation ✅
- Filter the transaction list to one cash account, and a **Balance** column shows the running balance after each row (`13`). The API gives the same: `POST /spending/cash-activities/search` with `includeCashBalances: true` and `endDate`. On 2024-06-30 it gave NOK 595,981.90, which matches an independent SQL sum.
- It has no balance assertions. The check against the statement has to be our own script.

### 7. Login with TOTP ❌
- Built in are a single password (Argon2 hash in an env var, JWT session cookie) and **OIDC**: any provider, with an allowlist of email/sub. TOTP or passkeys therefore need an identity provider, e.g. Pocket ID (passkeys) or Authelia (TOTP). That is a second service to host, keep up and back up, or a hosted IdP.

### 8. Hosting ✅
- One container: a 69 MB Alpine image with one Rust binary and the frontend, plus one SQLite file per profile. RAM was 20–40 MB idle.
- **Cold start:** 0.36 s from `docker start` to healthy, and login plus the first spending report took 0.19 s more (local, image cached). On a scale-to-zero host, add the VM boot time.
- **Cost (Fly.io list prices, 2026-12, iad/ewr):** a `shared-cpu-1x` 256 MB machine costs $2.19/month always on. Stopped, you pay only for its storage: rootfs $0.15/GB-month and a 1 GB volume $0.15/GB-month, so **about $0.30/month**, plus running hours. Frankfurt is about 15% more. The IdP for check 7 comes on top.
- Caveats: on start it syncs market data from Yahoo, which needs network access. An open browser tab holds an event stream open, which can keep an auto-stop machine awake.

### 9. Backup and restore ✅
- **Snapshot:** `POST /utilities/database/backup`, then `GET …/backups/{file}/download`, gives a complete SQLite file (13.5 MB for this data). **Restore tested:** put it in place as the profile's `app.db` in a new container. All 4 accounts, 1,451 activities and 734 category assignments came back.
- In the UI there is a password-protected portable `.wfbackup` and a restore that checks the backup first.
- **Open-format export:** `GET /utilities/export/{dataset}/{csv|json}`. The activities export includes category and splits. There are also exports of accounts, lots, realized gains, manual prices, budgets and more.

### 10. Budgets ✅
- Monthly targets per category with groups, rollovers and buffers (Spending → Budget). Not tried beyond seeing that they exist.

## Other observations
- Bank transactions have no time of day, so the list shows a made-up time ("1:00 PM"), the stored 12:00 UTC in Oslo time. This is cosmetic.
- Development is very active (last push to the repo on the day of testing), and the code base is large: core, spending, portfolio engine, AI and MCP. That is good for features and a risk for the stability of the unofficial API.
- AI assistant, Connect (paid broker sync) and goals are present but optional, and were ignored.

Screenshots: `screenshots/` (the numbers in brackets above). `05`, `07` and `08` put phone screens side by side.
