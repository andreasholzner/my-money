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

### The check on the real statements (US-18, US-19, US-23–US-27)

The recognizer is tested on samples made from the owner's statements, with names, addresses,
account numbers and amounts replaced (`testdata/statements/`). Whether it reads the real ones is
checked on the notebook, where they are, by a test that `cargo test` leaves out unless asked:

```sh
MY_MONEY_STATEMENTS=<DNB folder>:<N26 folder>:<DKB folder> \
MY_MONEY_KMYMONEY=data/Penger.kmy MY_MONEY_MAPPING=data/categories.toml \
    cargo test --lib real_statements -- --ignored --nocapture
```

`MY_MONEY_STATEMENTS` names the folders of the statements, separated by `:`; every PDF in them
and below is read. The KMyMoney file and the category mapping are those `my-money-convert` takes
(see "Converting the history from KMyMoney" below). The test converts the history in memory into
a ledger of its own in a temporary folder and uploads every statement to it, one by one. Nothing
is sent to the deployed app, and nothing of it is kept.

It prints how many statements were filed under each account, and passes only if every one of
them:

- is filed under an account, or is already there as another file of the same statement;
- is neither refused nor left in the list to file;
- has its opening balance read, which a new account made from it would start at (US-19);
- if it is a statement of a period ending in 2025 or later that an importer reads (DNB current
  and savings accounts, US-23, US-24; N26, US-25; DKB, US-26), is imported, and its opening
  balance plus its transactions gives its closing balance; or is replaced by a later issued
  statement of the account that covers its whole period (US-27). One whose period overlaps an
  imported statement's in part fails.

Otherwise it names each PDF that failed, and why. Run it after a change to the recognizer or an
importer, and after adding a missing account number in KMyMoney.

A change to what the recognizer or an importer reads raises its version, one per bank (`dnb-1`,
`n26-1`, …, in the recognizer and in each importer). After the deploy, the things to do on the
next use have a line for the statements an older version read, and one tap reads them all again
from the archive (US-28).

### The check on the real documents (US-21)

The bank documents (tax summaries, fee statements, letters, …) are checked the same way, on the
folders of all of DNB's, N26's and DKB's documents, statements included, in `MY_MONEY_DOCUMENTS`:

```sh
MY_MONEY_DOCUMENTS="<DNB folder>:<N26 folder>:<DKB folder>" \
MY_MONEY_KMYMONEY=data/Penger.kmy MY_MONEY_MAPPING=data/categories.toml \
    cargo test --release --lib real_bank_documents -- --ignored --nocapture
```

It prints a line for every PDF that is not a statement the app recognized: filed, with its bank,
account (or "the bank's own"), type and date; or "LEFT TO FILE", with what the app read of it if
it names an account the ledger does not have. Look through the list for anything filed wrong. It
passes unless a PDF is refused, or one is filed as a statement it did not recognize.

Note that `./data` also holds the KMyMoney file; the app only adds `ledger.db` and `archive/`
beside it. Set `MY_MONEY_DATA_DIR` to keep a trial run apart.

## On Fly.io

- **Image** (`Dockerfile`): the static musl binary on Alpine, which adds only a shell and the
  `sqlite3` CLI. It is built on Fly's remote builder with a pinned Rust version, so the notebook
  needs `flyctl` and `jq` and nothing else.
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

A logged-in browser can open them, but the binary uses the API key, sent as
`Authorization: Bearer <key>`: it needs no code from the phone and opens only these routes
(and the conversion's, below).
Make it on the settings screen (menu ☰ → *Einstellungen*). It is shown once, so copy it into
the binary's configuration then; the ledger keeps only its hash. Making a new key ends the old
one: do that if the notebook is lost. To check a key by hand:

```sh
curl -fsS -H "Authorization: Bearer $KEY" "https://$FLY_APP.fly.dev/api/backup/documents"
```

### Converting the history from KMyMoney (US-13 to US-15)

A one-time step: `my-money-convert`, built with the app (`cargo build --release`), reads the
KMyMoney file on the notebook and sends the converted history up to 31.12.2024 to the app,
which replaces **all** its accounts, categories, securities and transactions with it. The
KMyMoney file never leaves the notebook.

```sh
# 1. Draft the category mapping, then edit it: every category needs a German and a Norwegian
#    name; check the lines marked "not paired". A second draft refuses to overwrite the file.
my-money-convert draft data/Penger.kmy data/categories.toml

# 2. Convert, with the API key from the settings screen. Run again after changing the mapping.
MY_MONEY_API_KEY=<key> my-money-convert convert data/Penger.kmy data/categories.toml "https://$FLY_APP.fly.dev"
```

`convert` refuses while a category used up to the cutover has no mapping, and lists those. The
app replaces nothing unless the history matches what the command computed from the KMyMoney
file: every account's balance and every security's units at every month end, every category's
total per year and currency. Otherwise the command lists each difference (account, security or
category, month or year, both values) and ends with an error status. The route is
`POST /api/conversion`; besides the backup it is the only one the API key opens.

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
