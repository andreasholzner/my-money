# beancount + fava is no longer the plan; Firefly III rejected

**Status:** settled by [ADR-0004](0004-own-app.md): own app.

The brainstorm picked beancount files with fava as the UI. Re-examined, the deciding requirement is that the only manual change, assigning a category, happens through UI controls and never by editing text. fava can only recategorize by editing the beancount source of an entry, so fava as the only UI fails. beancount was never a requirement in itself, only a format that looked good in a first test. Firefly III, the strongest app with click-to-categorize, is rejected because it does not track securities (its documentation says so), and full securities tracking (quantities, prices, cost basis, value over time) is required. The remaining choice is between Sure (the maintained fork of Maybe Finance), Wealthfolio and an own app; a prototype of Sure and Wealthfolio against the same checklist decides it.

## Considered Options

Hard requirements used to judge them: multi-currency (NOK, EUR) with transfers between currencies; full securities tracking; categorizing through UI controls, usable on a phone; a built-in login with TOTP; a ledger that is easy to back up; programmatic import of history and new transactions; actively maintained. Scale-to-zero hosting is a strong preference, weighed against cost.

| Option | Verdict | Why |
|---|---|---|
| **Sure** (maintained fork of Maybe Finance) | **Candidate**, to be prototyped | Meets every hard requirement on paper. Open: needs Postgres + Redis (dumps instead of one file, scale-to-zero unclear), no balance assertions, transfers cannot be created through the API, phone UX untested. |
| **Own app** | **Candidate** | Fits exactly by construction; build cost matters little to the owner. Cost: reports, charts and login security are ours to maintain for good. |
| beancount + fava (the brainstorm's plan) | Rejected | fava recategorizes only by editing beancount source text; no built-in login. |
| Own categorization UI next to fava | Rejected | Clumsy: two UIs for one job. |
| rustfava, Lazy Beancount | Rejected | Same as fava (editing means source text, no login); rustfava is also young. |
| beancount-import | Rejected | Categorizes pending imports only, no phone UI, no login. |
| Paisa | Rejected | Changes are text edits; password-only login. |
| hledger + hledger-web | Rejected | hledger-web can add but not edit transactions and has no access control; in the brainstorm also judged weaker than fava. |
| Firefly III | Rejected | No securities tracking (stated in its documentation). |
| Actual Budget | Rejected | No real multi-currency support. |
| **Wealthfolio** | **Candidate**, to be prototyped | Single SQLite file, strong securities, likely a single server binary (easy scale-to-zero). Open: no built-in TOTP (needs a login provider in front), no documented import API, and whether categorizing bank transactions and looking back at spending is good enough in an investment-focused app, on a phone too. |
| Ghostfolio | Rejected | Investments only: no bank transactions or categories. |
| ezBookkeeping | Rejected | No securities. |
| Kresus | Rejected | No securities. |
| Akaunting | Rejected | No securities; no TOTP in core. |
| Odoo | Rejected | No securities module; far too heavy. |
| gnucash-web | Rejected | No login of its own; unmaintained since 2024. |
| Maybe Finance | Rejected | Archived in July 2025 (Sure continues it). |
| Budget Zen | Rejected | Archived; no multi-currency or securities. |
| Keep KMyMoney + own import/verify tool | Rejected (brainstorm) | Desktop-only; marking transactions reconciled means writing into the .kmy file. |
| CSV import into KMyMoney | Rejected (brainstorm) | Needs a CSV download next to each PDF; DNB's web UI is poor. |
| Fava at home behind a VPN | Rejected (brainstorm) | The only always-on device, the Home Assistant box, stays for home automation only. |
| Pre-built static report pages for the phone | Rejected | Poor UX; phone use is mostly glancing but may grow into drilling down. |
| Relaxing the no-text-editing requirement | Rejected | Out of the question. |

Sources: the candidate comparison and stack research of 2026-12-15 (not in the repo), and the brainstorm in finance.md.
