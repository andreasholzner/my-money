#!/usr/bin/env bash
# The single-page app in a headless browser against the real server (US-70,
# US-16): builds the app and the server, then runs the Playwright tests in
# e2e/. Needs `dx` (the version the Dockerfile pins) and Node; the first run
# installs Playwright and its Chromium.
set -euo pipefail
cd "$(dirname "$0")/.."

# Built as a deploy builds them, knowing their version (US-77, US-78).
MY_MONEY_COMMIT=$(git rev-parse HEAD)
MY_MONEY_COMMIT_DATE=$(TZ=UTC git log -1 --format=%cd --date=format-local:%Y-%m-%dT%H:%M:%SZ)
export MY_MONEY_COMMIT MY_MONEY_COMMIT_DATE

(cd crates/ui && dx build --release --platform web)
cargo build --bin my-money

cd e2e
if [ ! -d node_modules ]; then
  npm ci
  npx playwright install --with-deps chromium
fi
npx playwright test "$@"
