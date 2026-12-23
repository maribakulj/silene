#!/usr/bin/env bash
# container.sh <package .deb>: builds the image around the binary of the
# package, and runs it as its user would.
set -euxo pipefail
context=$(mktemp -d)
dpkg-deb --fsys-tarfile "$1" | tar -x -C "$context" --strip-components=3 ./usr/bin/silene 2>/dev/null ||
    dpkg-deb --fsys-tarfile "$1" | tar -x -C "$context" --strip-components=2 usr/bin/silene
mkdir "$context/data"
ls -lR "$context"
docker build --tag silene --file packaging/Containerfile "$context"
docker image inspect silene --format '{{.Size}} bytes, user {{.Config.User}}'

start() {
    docker run --detach --name silene --publish 127.0.0.1:8080:7453 --volume silene:/data \
        --read-only --cap-drop ALL --security-opt no-new-privileges silene
    for _ in $(seq 60); do
        if [ "$(docker inspect -f '{{.State.Health.Status}}' silene)" = healthy ]; then return; fi
        sleep 1
    done
    docker logs silene
    return 1
}
start
docker logs silene
code=$(docker logs silene | grep -oE '[0-9A-Z]{5}(-[0-9A-Z]{5}){3}')
page() { curl -sS -o /dev/null -w '%{http_code}' "$@"; }
[ "$(page http://127.0.0.1:8080/admin)" = 401 ]
# Nothing is published yet.
[ "$(page http://127.0.0.1:8080/)" = 503 ]
[ "$(page --cookie-jar jar --data "code=$code" http://127.0.0.1:8080/enter)" = 303 ]
[ "$(page --cookie jar --data language=fr http://127.0.0.1:8080/admin/language)" = 403 ]
proof=$(curl -sS --cookie jar http://127.0.0.1:8080/admin/language | grep -oE 'name="proof" value="[0-9a-f]+' | head -1 | cut -d'"' -f4)
[ "$(page --cookie jar --data "language=fr&proof=$proof" http://127.0.0.1:8080/admin/language)" = 303 ]
[ "$(docker top silene -o pid,uid | tail -1 | awk '{print $2}')" = 65532 ]

: "Stops at once when asked, and finds its data again"
time docker stop --time 20 silene
[ "$(docker inspect -f '{{.State.ExitCode}}' silene)" = 0 ]
docker rm silene
start
docker logs silene | grep "Silene sert"
# Someone has come in: the logs give no more codes.
if docker logs silene | grep -E '[0-9A-Z]{5}(-[0-9A-Z]{5}){3}'; then exit 1; fi
docker rm --force silene
