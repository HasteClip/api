#!/bin/sh
# Run the server on this computer, for working on it:
#
#   scripts/dev.sh          the server, at http://localhost:8080 (the API and
#                           share pages) and http://127.0.0.1:8080 (the web
#                           app: another host, as in production). The web app
#                           is built first if it isn't yet (web/, with npm).
#   scripts/dev.sh test     the tests
#   scripts/dev.sh db       just the database
#   scripts/dev.sh s3       just the S3 server (versitygw, in .dev/s3)
#   scripts/dev.sh stop     stop the database and the S3 server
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

# An S3 server of its own (versitygw, on disk in .dev/s3, port 9000), fetched
# the first time and checked against its published checksum, with the bucket
# made: sharing and cloud storage work as they do with the real bucket.
VGW=v1.11.0
s3() {
    mkdir -p .dev/bin .dev/s3
    if [ ! -x .dev/bin/versitygw ]; then
        case "$(uname -s)_$(uname -m)" in
        Darwin_arm64) arch=Darwin_arm64 ;; Darwin_x86_64) arch=Darwin_x86_64 ;;
        Linux_x86_64) arch=Linux_x86_64 ;; Linux_aarch64) arch=Linux_arm64 ;;
        *) echo "No versitygw for this system: set S3_* in .dev/env" >&2; return 1 ;;
        esac
        tmp=$(mktemp -d)
        base=https://github.com/versity/versitygw/releases/download/$VGW
        curl -fsSL -o "$tmp/vgw.tar.gz" "$base/versitygw_${VGW}_$arch.tar.gz"
        curl -fsSL -o "$tmp/checksums.txt" "$base/checksums.txt"
        want=$(grep "_$arch.tar.gz" "$tmp/checksums.txt" | cut -d' ' -f1)
        got=$(shasum -a 256 "$tmp/vgw.tar.gz" | cut -d' ' -f1)
        [ -n "$want" ] && [ "$want" = "$got" ] || { echo "versitygw's checksum doesn't match" >&2; return 1; }
        tar -xzf "$tmp/vgw.tar.gz" -C "$tmp" && cp "$tmp"/versitygw_*/versitygw .dev/bin/
    fi
    if ! curl -s -o /dev/null http://127.0.0.1:9000/; then
        ROOT_ACCESS_KEY=devaccess ROOT_SECRET_KEY=devsecret12345 \
            nohup .dev/bin/versitygw --port 127.0.0.1:9000 posix .dev/s3 >.dev/s3.log 2>&1 &
        sleep 1
    fi
    curl -s -o /dev/null -X PUT --aws-sigv4 "aws:amz:us-east-1:s3" --user devaccess:devsecret12345 \
        http://127.0.0.1:9000/hasteclip-dev
}

case "${1:-run}" in
db) db ;;
s3) s3 ;;
stop)
    "$(pg_bin)/pg_ctl" -D .dev/pg stop
    pkill -f "versitygw --port 127.0.0.1:9000" || true
    ;;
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
    s3
    export S3_ENDPOINT=http://127.0.0.1:9000 S3_REGION=us-east-1 S3_PATH_STYLE=1 S3_BUCKET=hasteclip-dev
    export S3_ACCESS_KEY=devaccess S3_SECRET_KEY=devsecret12345
    # Cloud storage's master key: made once, kept in .dev.
    [ -f .dev/master-key ] || head -c 32 /dev/urandom | base64 >.dev/master-key
    MASTER_KEY=$(cat .dev/master-key)
    export MASTER_KEY
    [ -f .dev/env ] && . ./.dev/env
    exec cargo run
    ;;
*)
    echo "scripts/dev.sh [run|test|db|s3|stop]" >&2
    exit 2
    ;;
esac
