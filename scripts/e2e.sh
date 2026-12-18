#!/usr/bin/env bash
# The single-page app in a headless browser against the real server (US-70,
# US-16): builds the app and the server, then runs the Playwright tests in
# e2e/. Needs `dx` (the version the Dockerfile pins) and Node; the first run
# installs Playwright and its Chromium.
set -euo pipefail
cd "$(dirname "$0")/.."

(cd crates/ui && dx build --release --platform web)
cargo build --bin my-money

cd e2e
if [ ! -d node_modules ]; then
  npm ci
  npx playwright install --with-deps chromium
fi
npx playwright test "$@"
