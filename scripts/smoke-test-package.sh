#!/usr/bin/env bash
# Starts the packaged HomeCloud (deploy/compose.yml) from locally built
# images and checks the things a person does first: the page loads, the
# owner account can be created, the library is scanned, search finds a
# file by the words in it, photo understanding is available, and a backup
# brings everything back on a new machine.
#
#   docker build -f docker/api.Dockerfile -t ghcr.io/lewisjohnvillamor/homecloud-api:smoke .
#   docker build -f docker/web.Dockerfile -t ghcr.io/lewisjohnvillamor/homecloud-web:smoke .
#   scripts/smoke-test-package.sh smoke
#
# Leaves nothing behind: the containers, volume and temporary library are
# removed on exit, pass or fail.
set -euo pipefail

version="${1:-smoke}"
port="${SMOKE_PORT:-3990}"
origin="http://127.0.0.1:${port}"
here="$(cd "$(dirname "$0")/.." && pwd)"
work="$(mktemp -d)"
project="homecloud-smoke-$$"

cleanup() {
  docker compose -p "$project" -f "$here/deploy/compose.yml" --env-file "$work/.env" down -v >/dev/null 2>&1 || true
  rm -rf "$work"
}
trap cleanup EXIT

# The user the API runs as: whoever runs this, unless told otherwise (to
# prove the image does not need root when this is run as root).
uid="${SMOKE_UID:-$(id -u)}"
gid="${SMOKE_GID:-$(id -g)}"

mkdir -p "$work/library/notes" "$work/backup"
printf 'Invoice 4021 for one standby generator.\n' > "$work/library/notes/invoice.txt"
chown -R "$uid:$gid" "$work/library" "$work/backup" 2>/dev/null || true

cat > "$work/.env" <<ENV
HOMECLOUD_VERSION=$version
HOMECLOUD_PORT=$port
HOMECLOUD_LIBRARY=$work/library
HOMECLOUD_PUBLIC_ORIGIN=$origin
POSTGRES_PASSWORD=smoke-test-only
HOMECLOUD_UID=$uid
HOMECLOUD_GID=$gid
HOMECLOUD_MODELS=$work/models
HOMECLOUD_BACKUP=$work/backup
ENV

compose() { docker compose -p "$project" -f "$here/deploy/compose.yml" --env-file "$work/.env" "$@"; }

echo "starting the package"
compose up -d --wait --wait-timeout 180

check() { echo "ok: $1"; }
fail() { echo "FAILED: $1" >&2; compose logs --tail 80 >&2; exit 1; }

curl -fsS "$origin/" >/dev/null || fail "the web app answers"
check "the web app answers"

[ "$(curl -fsS "$origin/health/ready")" = '{"status":"ready"}' ] || fail "the API is ready through the web app"
check "the API is ready through the web app"

jar="$work/cookies"
curl -fsS -c "$jar" -D "$work/setup-headers" -H "Origin: $origin" -H 'Content-Type: application/json' \
  -d '{"display_name":"Owner","password":"a long enough smoke-test passphrase","library_name":"Home"}' \
  "$origin/api/v1/setup" >/dev/null || fail "the owner account can be created"
check "the owner account can be created"

# The public origin is plain http, as on a home network: a Secure cookie
# would never be sent back by a browser, and signing in would fail.
grep -i '^set-cookie:' "$work/setup-headers" | grep -qi 'secure' \
  && fail "the session cookie works over plain http (it is marked Secure)"
check "the session cookie works over plain http"

library="$(compose exec -T postgres psql -U homecloud -d homecloud -tAc 'select id from libraries limit 1' | tr -d '[:space:]')"
[ -n "$library" ] || fail "setup created a library"

curl -fsS -b "$jar" -H "Origin: $origin" -H 'Content-Type: application/json' -d '{}' \
  "$origin/api/v1/libraries/$library/scan" >/dev/null || fail "a scan starts"
for _ in $(seq 1 60); do
  status="$(curl -fsS -b "$jar" "$origin/api/v1/libraries/$library/scan")"
  case "$status" in *'"running":false'*'"finished_at":"'*) break ;; esac
  sleep 1
done
check "the library is scanned"

curl -fsS -b "$jar" "$origin/api/v1/libraries/$library/search?q=generator" | grep -q '"invoice.txt"' \
  || fail "search finds a document by the words in it"
check "search finds a document by the words in it"

ai="$(curl -fsS -b "$jar" "$origin/api/v1/libraries/$library/ai")"
echo "$ai" | grep -q '"ocr_available":true' || fail "text recognition is installed: $ai"
echo "$ai" | grep -q '"objects_available":true' || fail "photo understanding is installed: $ai"
echo "$ai" | grep -q '"objects_model":"yolox_s.onnx"' || fail "the bundled model is in use: $ai"
check "text recognition and photo understanding are installed (yolox_s.onnx)"

running_as="$(compose exec -T api id -u | tr -d '[:space:]')"
[ "$running_as" = "$uid" ] && [ "$running_as" != 0 ] || fail "the API runs as the library's owner, not root (it runs as $running_as)"
check "the API runs as the library's owner, not root"

backup() { curl -fsS -b "$jar" "$origin/api/v1/server/backup"; }
curl -fsS -b "$jar" -H "Origin: $origin" -H 'Content-Type: application/json' -d '{}' \
  "$origin/api/v1/server/backup/run" >/dev/null || fail "a backup starts"
for _ in $(seq 1 60); do
  case "$(backup)" in *'"running":null'*) break ;; esac
  sleep 1
done
backup | grep -q '"state":"done"' || fail "the server is backed up and the backup checked: $(backup)"
check "the server is backed up and the backup checked"

# A new machine: no database, no files, only the backup disk.
compose down -v >/dev/null 2>&1
mv "$work/library" "$work/library-before"
mkdir "$work/library"
chown "$uid:$gid" "$work/library" 2>/dev/null || true
compose run --rm api restore || fail "the backup is restored"
diff -r -x '.homecloud-*' "$work/library-before" "$work/library" || fail "every file came back"
check "every file came back"
compose up -d --wait --wait-timeout 180
curl -fsS -c "$jar" -H "Origin: $origin" -H 'Content-Type: application/json' \
  -d '{"display_name":"Owner","password":"a long enough smoke-test passphrase"}' \
  "$origin/api/v1/auth/login" >/dev/null || fail "the owner signs in to the restored server"
check "the owner signs in to the restored server"

echo "package smoke test passed"
