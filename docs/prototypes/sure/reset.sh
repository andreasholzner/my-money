#!/bin/sh
# PROTOTYPE, wipe me: throw away all data, start a fresh Sure and seed dummy data.
set -e
cd "$(dirname "$0")"
[ -f .env ] || echo "SECRET_KEY_BASE=$(openssl rand -hex 64)" > .env
docker compose down
rm -rf PROTOTYPE-data && mkdir -p PROTOTYPE-data/storage && chmod 777 PROTOTYPE-data/storage
docker compose up -d
until curl -sf localhost:3000/up >/dev/null; do sleep 1; done
docker compose exec -T web bin/rails runner - < setup.rb | tail -1 > PROTOTYPE-data/setup.json
node seed.mjs < PROTOTYPE-data/setup.json | tee PROTOTYPE-data/seed.log
