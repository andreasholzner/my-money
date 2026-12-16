#!/bin/sh
# PROTOTYPE, wipe me: throw away all data, start a fresh Wealthfolio and seed dummy data.
set -e
cd "$(dirname "$0")"
if [ ! -f .env ]; then  # dummy credentials, password "prototype"
  printf "WF_SECRET_KEY='%s'\nWF_AUTH_PASSWORD_HASH='%s'\n" "$(openssl rand -base64 32)" \
    "$(printf prototype | argon2 prototypesalt123 -id -e)" > .env
fi
docker compose down
rm -rf PROTOTYPE-data && mkdir -m 777 PROTOTYPE-data
docker compose up -d
until curl -sf localhost:8088/api/v1/healthz >/dev/null; do sleep 0.2; done
node seed.mjs
