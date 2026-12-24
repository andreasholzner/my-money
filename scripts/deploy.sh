#!/usr/bin/env bash
# Deploy the app to Fly.io (US-1). See docs/deployment.md for the first-time
# setup this assumes.
set -euo pipefail

cd "$(dirname "$0")/.."

# The app name is the hostname, kept out of the repository. It must be
# exported (`export FLY_APP=…`): a plain shell variable does not reach a script.
: "${FLY_APP:?export FLY_APP with the Fly app name}"

for tool in fly jq cargo; do
    command -v "$tool" >/dev/null || { echo "Refusing to deploy: $tool is not installed." >&2; exit 1; }
done

# `fly deploy` ships the directory as it is on disk, so only a clean tree
# guarantees that what runs is a commit.
if [[ -n "$(git status --porcelain)" ]]; then
    echo "Refusing to deploy: the working tree has uncommitted changes." >&2
    git status --short >&2
    exit 1
fi

# Exactly one machine: SQLite on a volume allows one writer, and a second
# machine would get a volume of its own, two ledgers drifting apart behind
# one address. `--ha=false` keeps the deploy from creating one; this catches
# one added by other means.
# Listed first, so a failing `fly` (not logged in, no such app) stops the
# script here instead of being counted as no machines.
listed=$(fly machines list --app "$FLY_APP" --quiet)
machines=$(grep -c . <<<"$listed" || true)
if (( machines > 1 )); then
    echo "Refusing to deploy: $FLY_APP has $machines machines, and must have exactly one." >&2
    exit 1
fi

# This commit's migrations rehearsed on a copy of the deployed ledger,
# pulled as the backup's snapshot with the backup binary's configuration
# (docs/deployment.md): a migration that fails on the ledger's data refuses
# the deploy here, instead of leaving a release that cannot boot. The first
# deploy has no ledger to rehearse on.
if (( machines > 0 )); then
    cargo run --release --quiet --bin my-money-rehearse || {
        echo "Refusing to deploy: the rehearsal of this commit's migrations failed (see above)." >&2
        exit 1
    }
fi

# A snapshot of the volume before every deploy: migrations run on boot, so
# rolling an image back past one needs the volume as it was. Taken while the
# old machine runs, crash-consistent, which SQLite's WAL recovers from as from
# a power cut. No attached volume (the very first deploy) means nothing to keep.
volume=$(fly volumes list --app "$FLY_APP" --json | jq -r '.[] | select(.attached_machine_id != null) | .id')
if [[ -n "$volume" ]]; then
    snapshots() { fly volumes snapshots list "$volume" --app "$FLY_APP" --json; }
    # `snapshots create` only schedules one and names no id, so the new
    # snapshot is the one that was not there before.
    known=$(snapshots | jq -c '[(. // [])[].id]')
    fly volumes snapshots create "$volume" --app "$FLY_APP"
    for (( waited = 0; ; waited += 10 )); do
        status=$(snapshots | jq -r --argjson known "$known" \
            '[(. // [])[] | select(.id as $id | $known | index($id) | not)] | last | .status // "waiting"')
        [[ "$status" == created ]] && break
        if [[ "$status" == failed ]] || (( waited >= 600 )); then
            echo "Refusing to deploy: the snapshot of $volume is $status." >&2
            exit 1
        fi
        sleep 10
    done
    echo "Snapshot of $volume created."
fi

# The commit deployed, which the app shows and compares (US-77, US-78).
commit=$(git rev-parse HEAD)
commit_date=$(TZ=UTC git log -1 --format=%cd --date=format-local:%Y-%m-%dT%H:%M:%SZ)

exec fly deploy --app "$FLY_APP" --ha=false --remote-only \
    --build-arg MY_MONEY_COMMIT="$commit" \
    --build-arg MY_MONEY_COMMIT_DATE="$commit_date"
