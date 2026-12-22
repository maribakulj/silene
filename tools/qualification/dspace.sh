#!/usr/bin/env bash
# dspace.sh VERSION: the containers its publisher makes. Hidden: a withdrawn
# item.
source "$(dirname "$0")/common.sh"
VERSION="$1"
URL="http://127.0.0.1:8080"
git clone -q --depth 1 --branch "dspace-$VERSION" https://github.com/DSpace/DSpace.git "$WORK/dspace"
# As its servers do: the pages beside the interface are another program's.
export DSPACE_VER="dspace-$VERSION" COMPOSE_PROJECT_NAME=silene-dspace
compose() { docker compose -f "$WORK/dspace/docker-compose.yml" -f "$WORK/q.yml" "$@"; }
cat >"$WORK/q.yml" <<YAML
services:
  dspace:
    environment:
      dspace__P__server__P__url: $URL/server
      dspace__P__ui__P__url: $URL
    volumes: ["$WORK/seed:/silene"]
YAML
mkdir -p "$WORK/seed/items"
cat >"$WORK/seed/structure.xml" <<'XML'
<import_structure><community><name>Q</name><collection><name>Q</name></collection></community></import_structure>
XML
n=0
for title in "Silene visible 1" "Silene visible 2" "Silene visible 3" "$CANARY"; do
    n=$((n + 1))
    mkdir "$WORK/seed/items/$n"
    : >"$WORK/seed/items/$n/contents"
    cat >"$WORK/seed/items/$n/dublin_core.xml" <<XML
<dublin_core><dcvalue element="title" qualifier="none">$title</dcvalue>
<dcvalue element="contributor" qualifier="author">Martin, Anne</dcvalue>
<dcvalue element="date" qualifier="issued">200$n</dcvalue></dublin_core>
XML
done
chmod -R a+rwX "$WORK/seed"
compose up -d
wait_for "$URL/server/api" 400
tool() { compose exec -T dspace /dspace/bin/dspace "$@"; }
tool create-administrator -e q@example.org -f Q -l Q -c en -p "$(head -c 12 /dev/urandom | base64)"
tool structure-builder -f /silene/structure.xml -o /silene/made.xml -e q@example.org
COLLECTION="$(sed -n 's/.*<collection identifier="\([^"]*\)".*/\1/p' "$WORK/seed/made.xml")"
tool import -a -e q@example.org -c "$COLLECTION" -s /silene/items -m /silene/map.txt
HIDDEN="$(awk '$1 == 4 { print $2 }' "$WORK/seed/map.txt")"
tool metadata-export -i "$HIDDEN" -f /silene/hidden.csv
ID="$(tail -1 "$WORK/seed/hidden.csv" | cut -d, -f1 | tr -d '"')"
printf 'id,collection,action\n%s,%s,withdraw\n' "$ID" "$COLLECTION" >"$WORK/seed/withdraw.csv"
tool metadata-import -e q@example.org -s -f /silene/withdraw.csv
tool index-discovery -b
tool oai import -c
tell "SILENE_Q_URL=$URL/server/"
