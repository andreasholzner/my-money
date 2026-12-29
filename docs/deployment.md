# Deployment: running my-money on Fly.io (US-1)

my-money is one Rust binary. The ledger (one SQLite file) and the statement archive (files) live
in one data directory, which on Fly.io is a persistent volume
([ADR-0007](adr/0007-fly-io-stop-when-idle-sqlite.md)). The setup follows trip-archive's.

## Running it on the notebook

The screens are a single-page app ([ADR-0006](adr/0006-dioxus-spa.md)) in `crates/ui`, built by
`dx`, Dioxus's CLI, in the version the `Dockerfile` pins (`DX_VERSION`, the same as the `dioxus`
crate), for the `wasm32-unknown-unknown` target. Build it, then start the server, which serves it:

```sh
rustup target add wasm32-unknown-unknown            # once
(cd crates/ui && dx build --release --platform web)
MY_MONEY_PASSWORD=<any password> cargo run
```

Without a built app the server still starts and says so; the login, its own page, works without
it.

| Variable             | Default          | Purpose                                                                                                         |
|----------------------|------------------|-----------------------------------------------------------------------------------------------------------------|
| `MY_MONEY_DATA_DIR`  | `./data`         | The ledger (`ledger.db`) and the statement archive (`archive/`). Created on the first start.                    |
| `MY_MONEY_BIND_ADDR` | `127.0.0.1:3000` | Where to listen, as `IP:port`. Loopback unless set; the container sets `0.0.0.0:3000`. Anything else refuses the boot. |
| `MY_MONEY_SPA_DIR`   | `./target/dx/my-money-ui/release/web/public` | The app's built bundle: `index.html` and `assets/`. The image sets `/app/spa`. |
| `MY_MONEY_PASSWORD`  | none             | The one password that opens the app (US-2). Required: without it, or with a blank one, the app refuses to start. |
| `MY_MONEY_GITHUB_API` | `https://api.github.com` | Where the deployed version is compared to the default branch (US-78). The end-to-end tests point it at a closed port. |
| `RUST_LOG`           | `my_money=info`  | The usual `tracing-subscriber` filter.                                                                          |

Two variables are read when building, not when running: `MY_MONEY_COMMIT` (the full hash) and
`MY_MONEY_COMMIT_DATE` (UTC, `2026-12-19T17:19:59Z`), the version the server and the app show in
the settings and compare (US-77, US-78). `scripts/deploy.sh` and `scripts/e2e.sh` set them from
git; a build without them knows no version, and then neither reminds of a reload nor asks GitHub.

### Tests

`cargo test` tests the server, its JSON API included. `scripts/e2e.sh` builds the app and the
server and drives the app in a headless Chromium against the real server, on a ledger of its own
filled with made-up accounts (Playwright, in `e2e/`; needs Node). The first run installs
Playwright and its browser.

## The commands on the notebook

The KMyMoney file and the real statements never leave the notebook (Privacy in `finance.md`).
What is done with them runs there, as `my-money-convert`, built with the app
(`cargo build --release`; then `target/release/my-money-convert`):

```text
my-money-convert [--config <file>] draft
my-money-convert [--config <file>] convert
my-money-convert [--config <file>] check [statements] [documents] [kmymoney] [vps] [union]
my-money-convert [--config <file>] take-over
my-money-convert help
```

| Command     | Does                                                                                         | Sends to the app |
|-------------|----------------------------------------------------------------------------------------------|------------------|
| `draft`     | Writes a first category mapping to edit (US-14, US-15).                                      | nothing          |
| `convert`   | Converts the history from KMyMoney and replaces all of the app's data with it (US-13).       | the history      |
| `check`     | The local checks below, all five unless some are named.                                      | nothing          |
| `take-over` | Compares the statements with KMyMoney and sends the pairs it finds (US-29).                  | the pairs        |

Each ends with an error status on any failure. `check` also does if the check of the statements
or of the documents finds a problem; the differences from KMyMoney are only listed, since some
are known and left as they are.

### The configuration file

What the commands read is set in `my-money.toml` in the current folder, or the file `--config`
names. It is the owner's own and not in the repo (`.gitignore` leaves it out):

```toml
# The app, for `convert` and `take-over`.
app = "https://my-money.fly.dev"

# The KMyMoney file, and the category mapping `draft` writes and the owner edits.
kmymoney = "data/Penger.kmy"
mapping  = "data/categories.toml"

# The folders of the statements of the banks the app recognizes (DNB, N26, DKB, ING Diba,
# HypoVereinsbank, 1822direkt, BHW, Bank of Scotland, ATB, Postbank, Wüstenrot, Minveo): every PDF in
# them and below is taken for one, and `check statements` reports any other as left to file, as
# for the banks whose letters share the statements' folder.
statements = ["~/Bank/DNB/Kontoutskrift", "~/Bank/N26/Kontoauszüge", "~/Bank/DKB/Kontoauszüge",
              "~/Bank/ING Diba/Girokonto", "~/Bank/ING Diba/Extrakonto", "~/Bank/HypoVereinsbank",
              "~/Bank/1822direkt", "~/Bank/BHW", "~/Bank/Bank of Scotland", "~/Bank/ATB",
              "~/Bank/Postbank", "~/Bank/Wüstenrot", "~/Bank/Minveo"]

# The folders of all their documents, statements included, and of the banks that send only
# other documents (Union Investment, Storebrand). The statements' folders if left out.
documents = ["~/Bank/DNB", "~/Bank/N26", "~/Bank/DKB", "~/Bank/ING Diba", "~/Bank/HypoVereinsbank",
             "~/Bank/1822direkt", "~/Bank/BHW", "~/Bank/Bank of Scotland", "~/Bank/ATB",
             "~/Bank/Postbank", "~/Bank/Wüstenrot", "~/Bank/Union Investment", "~/Bank/Storebrand",
             "~/Bank/Minveo"]
```

A relative path is taken from the folder the file is in, `~/` from the home folder. A setting the
command does not know is refused, so a misspelt one is not quietly left out. The API key is not in
the file: `convert` and `take-over` take it from `MY_MONEY_API_KEY`, so it is in no file and no
shell history (`read -s MY_MONEY_API_KEY && export MY_MONEY_API_KEY`).

### The local checks (`check`)

The recognizer and the importers are tested on samples made from the owner's statements, with
names, addresses, account numbers and amounts replaced (`testdata/`). Whether they read the real
ones is checked on the notebook, where they are. `check statements` and `check documents` convert
the accounts from the KMyMoney file in memory into a ledger of their own in a temporary folder,
and file every PDF into it one by one, as an upload would. Nothing is sent to the deployed app,
and nothing of it is kept. A PDF the reader cannot read at all is named as such.

**`check statements`** (US-18, US-19, US-23–US-27) prints how many statements were filed under
each account. It finds a problem in any statement that is not:

- filed under an account, or already there as another file of the same statement; one of an
  account the ledger has that names a depot it lacks, as Minveo's do, makes the depot as the list
  to file proposes it (US-92), as the owner would, and is filed then (US-85);
- neither refused nor left in the list to file;
- read with its opening balance, which a new account made from it would start at (US-19);
- if it is a statement of a period ending in 2025 or later that an importer reads (DNB current
  and savings accounts, US-23, US-24; N26, US-25; DKB, US-26), imported, with its opening balance
  plus its transactions giving its closing balance; or replaced by a later issued statement of
  the account that covers its whole period (US-27). One whose period overlaps an imported
  statement's in part is a problem.

Run it after a change to the recognizer or an importer, and after adding a missing account number
in KMyMoney.

**`check documents`** (US-21, US-79) prints a line for every PDF in the documents' folders that is not a
statement the app recognized: filed, with its bank, account (or "the bank's own"), type and date;
or "LEFT TO FILE", with what the app read of it if it names an account the ledger does not have.
Look through the list for anything filed wrong. It finds a problem if a PDF is refused, or one is
filed as a statement the app did not recognize. The PDFs are filed under the names of their files,
as an upload would be: a bank document that prints no date of its own is dated by its file's name
(US-79). The statements that name a depot are filed first, making it as proposed, so the depot's
documents are listed under it (US-85).

**`check kmymoney`** (US-29, US-63) reads every statement in the statements' folders, of any
year, with the app's recognizer and importers, and the statements the app only files with readers
of their own: ING Diba's, HypoVereinsbank's, 1822direkt's, BHW's, Bank of Scotland's, ATB's,
Wüstenrot's and Postbank's. A statement that cannot be read in full, or whose opening balance and
transactions do not give its closing balance, is listed as not compared. It compares the others
per account with the KMyMoney file:
transactions pair up by booking date and amount. What is left pairs up where KMyMoney dates it
otherwise: the same amount up to 7 days apart, the nearest first, or one statement line against
two or three KMyMoney transactions of one day that add up to it (DKB's quarterly interest, split
into debit and credit interest in KMyMoney). These pairs are counted per account, not listed, and
count on the statement's day in the balances; two KMyMoney transactions of one day that cancel
each other out are left aside and counted. Only the days the statements cover are compared,
up to 31.03.2025, the day KMyMoney was reconciled to; a statement replaced by a later issued one
is left out (US-27). It lists by account and year:

- the transactions only in KMyMoney (with its payee and memo) and only on a statement (with its
  statement text);
- the month ends where KMyMoney's balance is not the statement's;
- the statements not read in full, the statements of an account KMyMoney does not have, and the
  KMyMoney categories the mapping lacks (their pairs go without a category).

A difference where KMyMoney is wrong is fixed in KMyMoney, then `convert` again; one where an
importer is wrong is fixed in the importer. The check is done when every difference is
explained: for January–March 2025 by a fix, before that also as "KMyMoney is known to differ
here, left as is".

**`check vps`** (US-55) reads VPS's documents of the ASK's shares among the documents' folders:
the notices of change ("Endringsmelding"), the notices of payment ("Melding om utbetaling") and the
year-end statements ("Årsoppgave", "Beholdningsoppgave"). The app imports those of 2025 on; those
up to 2024, whose lots, buys and dividends the history from KMyMoney holds, are compared with
KMyMoney's trades of the security they name ("BOUVET ASA" is KMyMoney's "Bouvet"): each lot or buy
with a buy of its day, shares and amount, each dividend with a dividend of its day and amount,
printed on several documents or not, and the shares each document says are held with KMyMoney's
on its day. It lists what is on a document only, KMyMoney's buys and dividends of those years on
no document, the shares held that differ and the documents not read in full, and counts what
agrees. A difference is only listed; how one is handled is decided once the check has run.

**`check union`** (US-56) reads Union Investment's yearly statements of the UnionDepot
("Jahresdepotauszug") among the documents' folders. The app imports their Abrechnung from 2025 on;
the bookings up to 2024, which the history from KMyMoney holds, are compared with KMyMoney's
trades of the fund they name ("UniGlobal Vorsorge" is KMyMoney's "UniGlobal"): each sale for the
depot fee, allowance and payment in with a trade of its units up to 7 days after the day of its
price, as KMyMoney dates them by the day the money moved, and with the money it moved, the load
in it; and the units each statement carries over, holds at the end of its Abrechnung and in its
Depotauszug with KMyMoney's on their day. It lists what is on a statement only or with another
amount, KMyMoney's trades of those years on no statement, the units that differ and the
statements not read in full, and counts what agrees. A difference is only listed.

A change to what the recognizer or an importer reads raises its version, one per bank (`dnb-1`,
`n26-1`, …, in the recognizer and in each importer). After the deploy, the things to do on the
next use have a line for the statements an older version read, and one tap reads them all again
from the archive (US-28).

### Taking KMyMoney's categories over (`take-over`, US-29)

`take-over` makes the same comparison as `check kmymoney` and sends every pair it finds to the app
with the API key (`POST /api/kmymoney-pairs`): the statement text, with KMyMoney's payee and
categories. The app keeps them all, of any year, to learn payees and categories from (US-35,
US-38, US-39), in place of those sent before. Onto each imported transaction of January–March
2025 that paired up it puts KMyMoney's category, marked "aus KMyMoney" / "fra KMyMoney" in the
transaction list; a category the owner set stays. It prints how many categories it took over,
how many it left, and for how many pairs it found no imported transaction, as their statement is
not uploaded yet, or its importer reads its text otherwise now. Running it again changes nothing
more. `convert` drops the pairs and what was taken over, so run `take-over` again after it.

## On Fly.io

- **Image** (`Dockerfile`): the static musl binary on Alpine, which adds only a shell and the
  `sqlite3` CLI. It is built on Fly's remote builder with a pinned Rust version. The notebook
  needs `flyctl`, `jq` and the Rust toolchain, which builds the rehearsal of the migrations (below)
  and the backup binary.
- **Machine** (`fly.toml`): one `shared-cpu-1x` machine with 256 MB in `fra` (Frankfort). It is
  stopped when idle and started by the next request. Stopping sends `SIGTERM`: the server
  finishes the requests in flight and closes the ledger, so its WAL is folded into the database
  file.
- **Volume**: `/data`, holding the ledger and the statement archive. It starts at 1 GB and grows
  by 1 GB at a time up to 5 GB. Snapshots are taken daily and before every deploy, and kept 14
  days.
- **Address**: `https://<app>.fly.dev` with Fly's certificate. Fly's edge answers plain HTTP
  with a redirect to HTTPS, so the request never reaches the app.
- **Health check**: a TCP check on port 3000. The server binds only once the ledger is open and
  migrated, so a release that cannot boot fails the deployment.

### Exactly one machine

SQLite on a volume allows one writer, and a volume belongs to one machine. A second machine would
get a volume of its own: two ledgers drifting apart behind one address. So `scripts/deploy.sh`
deploys with `--ha=false` and refuses to run when the app has more than one machine. That means a
deployment has a few seconds of downtime, and there is no failover.

### The app name

The app name is the hostname. It stays out of the repository: `fly.toml` has no `app` line, and
the deploy script reads the name from `FLY_APP`. Set it before any command below:

```sh
export FLY_APP=<the app name>
```

### First-time setup

```sh
curl -L https://fly.io/install.sh | sh    # flyctl
fly auth login
fly apps create "$FLY_APP"
scripts/deploy.sh                          # creates the machine and the volume
```

If the first deploy complains that there is no volume named `data`, create it and deploy again:

```sh
fly volumes create data --region fra --size 1 --app "$FLY_APP"
```

Before the first deploy, set the password (US-2) as a secret. `--stage` only stores it; the
deploy below picks it up:

```sh
fly secrets set MY_MONEY_PASSWORD='<the password>' --stage --app "$FLY_APP"
```

### Deploying a change

```sh
scripts/deploy.sh
```

It refuses to run with uncommitted changes, because `fly deploy` ships the directory as it is on
disk. It also refuses to run with more than one machine. It snapshots the volume and waits for the
snapshot before deploying, so an image can be rolled back past a migration it ran.

Before the snapshot it rehearses the migrations: `my-money-rehearse` pulls a snapshot of the
deployed ledger over the backup route and runs this commit's migrations on that copy, as the
server does on boot. Then it checks that the migrated copy passes SQLite's integrity check and has
no reference to a row that is not there. If any of this fails, the deploy is refused with the
error, and the running release and its ledger are left as they were. A release that would fail its
migrations on the real data is caught before it is shipped. The tests build their ledgers from
nothing, so they never meet a migration with rows already in its tables. The rehearsal uses the
backup binary's configuration ([below](#the-backup-binary-on-the-notebook-us-10)), its `app` and
`api_key`; it does not touch the backup folder. It prints which migrations it ran and on which
app, which must be `$FLY_APP`'s. The copy is kept in a private temporary folder and removed
afterwards. The very first deploy has no ledger and skips it. To rehearse without deploying:

```sh
cargo run --release --bin my-money-rehearse [-- --config <file>]
```

It rehearses only the migrations: what the server does after them on boot, reading the archive's
statements again, needs the archive, which the copy does not have.

### Changing the password

```sh
fly secrets set MY_MONEY_PASSWORD='<the new password>' --app "$FLY_APP"
```

Without `--stage` this restarts the machine with the new secret straight away. Sessions started
with the old password stay valid until they expire (30 days), so log out everywhere afterwards
(see below).

### Staying logged in, and logging out everywhere (US-5)

A login lasts 30 days on the device it was made on, counted from the login; then the next visit
asks for the password and a code again. The start page's button *Auf allen Geräten abmelden*
ends every session on every device at once, this one too, and leads back to the login screen.
Use it when a device with a session is lost or stolen, and after changing the password.

### The second factor (US-3)

The first login after a deployment without a second factor needs only the password. Every page
then leads to the setup screen: scan its QR code with an authenticator app, or type in the key
shown under it, and confirm the code the app shows. From then on a login needs the password and
a current code, and each code works only once. Setting it up ends every other session, because
they were started with the password alone.

A wrong code with the right password locks the login for a second, and each further wrong code
in a row doubles that, up to 5 minutes, so a code cannot be guessed within days. While it is
locked every login is refused, also with the right code, and looks like any other failed login.
A successful login starts the count again.

The secret is kept in the ledger, because the app has to make the same codes as the phone. A copy
of the ledger therefore holds the second factor, but not the password.

Setting it up shows 8 recovery codes (US-4), once only: write them down and keep them away from
the phone. If the phone is lost, a recovery code goes into the login's code field in place of the
app's code; each one works for one login, then never again. A wrong one locks the login like a
wrong code. The ledger keeps only their hashes.

Then, logged in with a recovery code, log out everywhere, since the lost phone may still hold a
session. Then reset the second factor, which also deletes the recovery codes left. The next login
needs only the password and leads to the setup again, with a new secret and new recovery codes.
The same reset gives recovery codes to a second factor set up before US-4:

```sh
fly ssh console --app "$FLY_APP" -C 'sqlite3 /data/ledger.db "DELETE FROM totp"'
```

### The backup and the API key (US-8)

The backup is pulled over HTTPS by the backup binary on the notebook
([ADR-0005](adr/0005-backups-pulled-by-a-notebook-binary.md)), from three routes, and confirmed
on a fourth (US-12):

| Route                              | Delivers                                                                        |
|------------------------------------|---------------------------------------------------------------------------------|
| `GET /api/backup/ledger`           | A snapshot of the ledger: one consistent state, to put in place of `ledger.db`. |
| `GET /api/backup/documents`        | Every file in the statement archive, as JSON `[{"path": …, "size": …}]`.        |
| `GET /api/backup/documents/<path>` | One of those files, its path as listed (percent-encoded in the URL).            |
| `POST /api/backup/confirmed`       | Nothing (204): records now as the moment of the last complete backup.           |

The binary confirms only once it has everything whole. The settings screen shows when that was;
more than 90 days ago, or never, and the things to do in the app's header remind of it.

Each response has a `Content-Length`, so an incomplete download shows. Changes made while a
backup is pulled may be missing from it; the next backup has them. The ledger's snapshot is made
in the machine's temp directory, not on the volume, so that needs room for one copy of the
ledger; without it the snapshot fails with a 500.

A logged-in browser can open them, but the backup binary (below) uses the API key, sent as
`Authorization: Bearer <key>`: it needs no code from the phone and opens only these routes
(and the conversion's, below).
Make it on the settings screen (menu ☰ → *Einstellungen*). It is shown once, so copy it into
the binary's configuration then; the ledger keeps only its hash. Making a new key ends the old
one: do that if the notebook is lost. To check a key by hand:

```sh
curl -fsS -H "Authorization: Bearer $KEY" "https://$FLY_APP.fly.dev/api/backup/documents"
```

### The backup binary on the notebook (US-10)

`my-money-backup` pulls the whole backup into a folder on the notebook, which borg backs up. It is
built with the app (`cargo build --release`; then `target/release/my-money-backup`):

```text
my-money-backup [--config <file>]
```

Its configuration is `~/.config/my-money/backup.toml` (or under `$XDG_CONFIG_HOME`), or the file
`--config` names:

```toml
app     = "https://<app>.fly.dev"   # https://, or http:// only to this machine
api_key = "<the key from the settings screen>"
folder  = "/run/media/<owner>/<disk>/my-money"
```

A relative folder is taken from the configuration's folder, `~/` from the home folder. A setting
the binary does not know is refused. The folder is laid out as the app's data directory, with the
beancount file (US-9) beside, so fava opens it there (`fava ledger.beancount`) and a restore copies
it as it is:

```text
ledger.db          the ledger's snapshot
ledger.beancount   the ledger as a beancount file
archive/…          every statement and bank document
```

A run builds the new backup in `.<name>.incoming` beside the folder and swaps the two in one step
(on a disk that cannot, such as vfat or exFAT, in two renames by way of `.<name>.previous`, which the
next run puts back if a run stopped between them) once everything has arrived whole, each download as long as its `Content-Length` and each document
as large as the list says. Until then the previous backup is untouched; afterwards the folder holds
exactly the new one, so a document removed in the app is gone from it, and anything else put in
the folder is too. borg keeps the older states. A document the previous backup holds at the same
path with the same size is hard-linked over (copied where the disk has no hard links) rather than
downloaded again. So the folder's parent must exist and be on the same disk: the folder is a folder
of its own on the disk, not the disk's mount point. If the parent is missing, as when the disk is
not mounted, the run fails without pulling anything.

Once the new backup is in place, and before the previous one is deleted, the binary tells the app (`POST /api/backup/confirmed`), which
shows the moment in the settings and reminds of a backup older than 90 days (US-12). A successful
run prints nothing. A failed one tells the app nothing, leaves the previous backup as it was, says
what failed on stderr and ends with an error status, so cron mails it, for example:

```text
MAILTO=<owner>
30 12 * * *  $HOME/bin/my-money-backup && borg create … /run/media/<owner>/<disk>/my-money
```

### Restoring from the backup (US-10)

For when the volume and its snapshots are lost, or the app moves to a fresh Fly app: the backup
folder (restored by borg if need be) copied onto a fresh volume. The ledger holds the second
factor, the sessions, the recovery codes and the API key's hash, so the login and the phone's
codes work as before, the backup binary goes on with the same key, and only the password, a Fly
secret, is not in the backup.

Into a **fresh app**, first set it up as in "First-time setup" above, the same password secret
included: `scripts/deploy.sh` makes a machine `M` on an empty volume `V`. Into the **existing app**,
`M` is its machine and `V` its volume:

```sh
fly machines list --app "$FLY_APP"; fly volumes list --app "$FLY_APP"    # → M, V
```

Then make a fresh volume and move the machine onto it, with a placeholder command, so no server
opens a ledger on the volume while it is filled, and with auto-stop off, since neither sftp nor ssh
counts as traffic. `--detach`, because nothing listens yet for the health check:

```sh
du -sh /path/to/my-money      # the volume needs twice this, the backup and its tar, in whole GB → N
fly volumes create data --size N --region fra --app "$FLY_APP"                                      # → V2
fly machine clone M --attach-volume V2:/data --override-cmd "sleep 86400" --detach --app "$FLY_APP" # → M2
fly machine update M2 --autostop=off --skip-health-checks --app "$FLY_APP"
fly machine destroy M --force --app "$FLY_APP"
tar -C /path/to/my-money -cf ~/restore.tar ledger.db archive
fly ssh sftp put ~/restore.tar /data/restore.tar --app "$FLY_APP"
fly ssh console --app "$FLY_APP"
```

If `clone` complains about zones, add `--volume-requires-unique-zone=false`. Inside the ssh
session:

```sh
rm -rf /data/restore && mkdir /data/restore && tar -xf /data/restore.tar -C /data/restore
sqlite3 /data/restore/ledger.db 'PRAGMA integrity_check; SELECT count(*) FROM txn; SELECT count(*) FROM document;'
# "ok" and a count; only then:
rm -rf /data/ledger.db* /data/archive
mv /data/restore/ledger.db /data/restore/archive /data/ && rm -rf /data/restore /data/restore.tar
```

Every step before the `mv` can be repeated. `scripts/deploy.sh` then brings back the server and
auto-stop from `fly.toml`, and snapshots the restored volume. Check, as after a deployment, that the
start page shows the ledger's creation date of before; log in with the password and a code from the
phone; and look through the overview and the statement archive. Then, and only then:

```sh
fly volumes destroy V --app "$FLY_APP"
rm ~/restore.tar
```

An automated test does the same with a pulled backup on the notebook: it copies `ledger.db` and
`archive/` into an empty data directory, and the app opened on it serves the same ledger and
documents to the same login.

### Converting the history from KMyMoney (US-13 to US-15)

A one-time step: `my-money-convert convert` reads the KMyMoney file on the notebook and sends the
converted history up to 31.12.2024 to the app, which replaces **all** its accounts, categories,
securities and transactions with it. The KMyMoney file never leaves the notebook. The paths and
the app come from the configuration file (see "The commands on the notebook" above).

```sh
# 1. Draft the category mapping, then edit it: every category needs a German and a Norwegian
#    name; check the lines marked "not paired". A second draft refuses to overwrite the file.
my-money-convert draft

# 2. Convert, with the API key from the settings screen. Run again after changing the mapping.
MY_MONEY_API_KEY=<key> my-money-convert convert
```

`convert` refuses while a category used up to the cutover has no mapping, and lists those. The
app replaces nothing unless the history matches what the command computed from the KMyMoney
file: every account's balance and every security's units at every month end, every category's
total per year and currency. Otherwise the command lists each difference (account, security or
category, month or year, both values) and ends with an error status. The route is
`POST /api/conversion`; besides the backup and the pairs of `take-over` it is the only one the
API key opens.

### On the phone (US-6)

Open the app in the phone's browser and add it to the home screen: in Safari on the iPhone with
*Share → Add to Home Screen*, in Chrome on Android with *⋮ → Add to Home screen* (or *Install
app*). The icon then opens the app in a window of its own, without the
browser's bars. The manifest and the icons are open without a login, since browsers fetch them
without the session's cookie; they show only the app's name and icon. On the iPhone the app on
the home screen keeps its own cookies, apart from Safari's, so it needs one login of its own.

The icon is drawn in `assets/icon.svg`; after changing it, run `assets/render-icons.sh` (needs
`rsvg-convert`) and commit the PNGs.

### After a deployment

These are platform settings that no test reaches, so check them by hand:

```sh
curl -sI "http://$FLY_APP.fly.dev/" | head -3              # 301 to https://
curl -sI "https://$FLY_APP.fly.dev/" | head -3             # 303 to /login
```

Then log in in the browser, with the password and a code from the authenticator app (on the first
deployment with US-3, set up the second factor first): the start page shows the ledger's creation
date. The creation date
is written once, when the ledger is first created. If it is the same after a redeploy, the volume
was kept.

Then check that the machine stops when idle and wakes on the next request. After a few minutes
without requests:

```sh
fly machines list --app "$FLY_APP"                                                   # state: stopped
fly logs --app "$FLY_APP" --no-tail | tail -3                                        # "my-money stopped"
curl -s -o /dev/null -w '%{http_code} %{time_total}s\n' "https://$FLY_APP.fly.dev/"   # 303, about 1 s
```

### Looking inside

```sh
fly ssh console --app "$FLY_APP"
sqlite3 /data/ledger.db
```

`fly ssh console` needs a running machine; any request wakes it.
