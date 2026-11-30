#!/bin/sh
# Run the server on this computer, for working on it:
#
#   scripts/dev.sh          the server, at http://localhost:8080 (the API and
#                           share pages) and http://127.0.0.1:8080 (the web
#                           app: another host, as in production). The web app
#                           is built first if it isn't yet (web/, with npm).
#   scripts/dev.sh test     the tests
#   scripts/dev.sh db       just the database
#   scripts/dev.sh stop     stop the database
#
# The database is a Postgres of its own in .dev/pg (port 54329, no
# password), made the first time. Sign-in codes are written to the log
# instead of emailed. Settings of your own (Stripe's test keys, a bucket)
# go in .dev/env as `export NAME=value` lines; see the README.
#
# Point the app at it with HASTECLIP_API=http://localhost:8080.
set -eu
cd "$(dirname "$0")/.."

pg_bin() {
    for d in "$(dirname "$(command -v pg_ctl 2>/dev/null || echo /nonexistent/x)")" \
        /Library/PostgreSQL/*/bin /opt/homebrew/opt/postgresql@*/bin /usr/lib/postgresql/*/bin; do
        [ -x "$d/pg_ctl" ] && { echo "$d"; return; }
    done
    echo "Postgres isn't installed (no pg_ctl found)." >&2
    exit 1
}

db() {
    PG=$(pg_bin)
    mkdir -p .dev
    if [ ! -d .dev/pg ]; then
        "$PG/initdb" -D .dev/pg -U postgres --auth=trust -E UTF8 --locale=C >/dev/null
    fi
    if ! "$PG/pg_ctl" -D .dev/pg status >/dev/null 2>&1; then
        "$PG/pg_ctl" -D .dev/pg -o "-p 54329 -k $PWD/.dev -c listen_addresses=localhost" -l .dev/pg.log -w start >/dev/null
    fi
    "$PG/psql" -h localhost -p 54329 -U postgres -tAc "select 1 from pg_database where datname = 'hasteclip'" |
        grep -q 1 || "$PG/createdb" -h localhost -p 54329 -U postgres hasteclip
}

case "${1:-run}" in
db) db ;;
stop) "$(pg_bin)/pg_ctl" -D .dev/pg stop ;;
test)
    db
    DATABASE_URL=postgres://postgres@localhost:54329/postgres cargo test
    ;;
run)
    db
    export DATABASE_URL=postgres://postgres@localhost:54329/hasteclip
    export SHARE_URL=http://localhost:8080 APP_URL=http://127.0.0.1:8080
    if [ ! -f web/dist/index.html ]; then
        (cd web && npm ci --no-audit --no-fund && npm run build)
    fi
    # No bucket of its own: sharing a clip fails, everything else works.
    export S3_BUCKET="${S3_BUCKET:-none}" S3_ACCESS_KEY="${S3_ACCESS_KEY:-none}" S3_SECRET_KEY="${S3_SECRET_KEY:-none}"
    export S3_ENDPOINT="${S3_ENDPOINT:-http://localhost:9}"
    [ -f .dev/env ] && . ./.dev/env
    exec cargo run
    ;;
*)
    echo "scripts/dev.sh [run|test|db|stop]" >&2
    exit 2
    ;;
esac
