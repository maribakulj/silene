#!/usr/bin/env bash
# index.sh elasticsearch|opensearch|solr VERSION
source "$(dirname "$0")/common.sh"
KIND="$1" VERSION="$2" PORT="${SILENE_Q_PORT:-9271}"
URL="http://127.0.0.1:$PORT"
JSON="content-type: application/json"
export ES_JAVA_OPTS="-Xms512m -Xmx512m" OPENSEARCH_JAVA_OPTS="-Xms512m -Xmx512m" JAVA_TOOL_OPTIONS=""

doc() { # NUMBER TITLE PUBLISHED
    echo "{\"id\":\"b$1\",\"title\":\"$2\",\"author\":\"Martin$1, Anne\",\"year\":\"190$1\",\"inventory\":\"Q.$1\",\"rights\":\"Droits Q.$1\",\"published\":\"$3\"}"
}
docs() {
    doc 1 "$ONE" yes; doc 2 "$TWO" yes; doc 3 "$THREE" yes; doc 4 "$CANARY" no
}

unpack() {
    mkdir -p "$WORK/server"
    tar --no-same-owner -xzf "$1" -C "$WORK/server" --strip-components=1
}

# Both refuse to run as root, as one is in many containers.
AS_OTHER=()
[ "$(id -u)" != 0 ] || AS_OTHER=(unshare --user --map-user=1000)

case "$KIND" in
elasticsearch | opensearch)
    if [ "$KIND" = elasticsearch ]; then
        fetch "https://artifacts.elastic.co/downloads/elasticsearch/elasticsearch-$VERSION-linux-x86_64.tar.gz" "$KIND-$VERSION.tgz"
        SECURITY="xpack.security.enabled: false"
    else
        fetch "https://artifacts.opensearch.org/releases/bundle/opensearch/$VERSION/opensearch-$VERSION-linux-x64.tar.gz" "$KIND-$VERSION.tgz"
        SECURITY="plugins.security.disabled: true"
    fi
    unpack "$ARCHIVES/$KIND-$VERSION.tgz"
    printf '%s\n' "http.port: $PORT" "discovery.type: single-node" \
        "cluster.routing.allocation.disk.threshold_enabled: false" "$SECURITY" \
        >"$WORK/server/config/$KIND.yml"
    keep server "${AS_OTHER[@]}" "$WORK/server/bin/$KIND"
    wait_for "$URL/_cluster/health?wait_for_status=yellow&timeout=5s" 180
    docs | while read -r doc; do
        id="$(sed 's/.*"id":"\([^"]*\)".*/\1/' <<<"$doc")"
        echo "{\"index\":{\"_id\":\"$id\"}}"
        echo "$doc"
    done | curl -fsS -H "$JSON" --data-binary @- "$URL/books/_bulk?refresh=true" >/dev/null
    later URL JSON CHANGED TWO doc <<'SH'
put() { curl -fsS -X PUT -H "$JSON" -d "$2" "$URL/books/_doc/$1?refresh=true"; }
put b1 "$(doc 1 "$CHANGED" yes)"
put b2 "$(doc 2 "$TWO" no)"
curl -fsS -X DELETE "$URL/books/_doc/b3?refresh=true"
SH
    tell "SILENE_Q_URL=$URL"
    ;;
solr)
    fetch "https://archive.apache.org/dist/solr/solr/$VERSION/solr-$VERSION-slim.tgz" "solr-$VERSION-slim.tgz"
    unpack "$ARCHIVES/solr-$VERSION-slim.tgz"
    # Not in cloud mode, which is the default from Solr 10.
    MODE=()
    [ "${VERSION%%.*}" -lt 10 ] || MODE=(--user-managed)
    "$WORK/server/bin/solr" start --force "${MODE[@]}" -p "$PORT" >"$WORK/server.log" 2>&1
    # Its default set of fields.
    CORE="$WORK/server/server/solr/books"
    mkdir -p "$CORE"
    cp -r "$WORK/server/server/solr/configsets/_default/conf" "$CORE/"
    curl -fsS "$URL/solr/admin/cores?action=CREATE&name=books&instanceDir=books" >>"$WORK/server.log"
    docs | paste -sd, | sed 's/^/[/; s/$/]/' |
        curl -fsS -H "$JSON" --data-binary @- "$URL/solr/books/update?commit=true" >/dev/null
    later URL JSON CHANGED TWO doc <<'SH'
send() { curl -fsS -H "$JSON" -d "$1" "$URL/solr/books/update?commit=true"; }
send "[$(doc 1 "$CHANGED" yes),$(doc 2 "$TWO" no)]"
send '{"delete":["b3"]}'
SH
    tell "SILENE_Q_URL=$URL/solr/"
    ;;
esac
