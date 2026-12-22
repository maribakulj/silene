#!/usr/bin/env bash
# omeka_s.sh VERSION: from the official archive, on PHP and MariaDB. Hidden
# too: a value of a public item, an item set, and the first title of a public
# set. A public item is in both sets, and names them, the hidden item and the
# one hidden later.
source "$(dirname "$0")/common.sh"
VERSION="$1" PORT="${SILENE_Q_PORT:-8421}"
URL="http://127.0.0.1:$PORT"
fetch "https://github.com/omeka/omeka-s/releases/download/v$VERSION/omeka-s-$VERSION.zip" "omeka-s-$VERSION.zip"
rm -rf "$WORK"/omeka-*/
unzip -qo "$ARCHIVES/omeka-s-$VERSION.zip" -d "$WORK"
database omeka_s
cat >"$WORK/omeka-s/config/database.ini" <<INI
user = "silene"
password = "$SILENE_Q_DB_PASSWORD"
dbname = "omeka_s"
host = "$SILENE_Q_DB_HOST"
INI
serve_php "$WORK/omeka-s" "$PORT"
wait_for "$URL/install"
PASSWORD="$(head -c 12 /dev/urandom | od -An -tx1 | tr -d ' \n')"
curl -fsS -o "$WORK/install.html" "$URL/install" \
    --data-urlencode "user[email]=q@example.org" --data-urlencode "user[email-confirm]=q@example.org" \
    --data-urlencode "user[name]=Q" --data-urlencode "user[password-confirm][password]=$PASSWORD" \
    --data-urlencode "user[password-confirm][password-confirm]=$PASSWORD" \
    --data-urlencode "settings[installation_title]=Silene Q" --data-urlencode "settings[time_zone]=UTC" \
    --data-urlencode "settings[locale]=" --data-urlencode "submit=Submit"

# A key to fill it; Silene uses none.
HASH="$(php -r 'echo password_hash("q", PASSWORD_BCRYPT);')"
sql omeka_s -e "INSERT INTO api_key (id, owner_id, label, credential_hash, created) VALUES ('q', 1, 'q', '$HASH', NOW())"
property() { sql omeka_s -N -e "SELECT p.id FROM property p JOIN vocabulary v ON v.id=p.vocabulary_id WHERE v.prefix='dcterms' AND p.local_name='$1'"; }
TITLE="$(property title)" CREATOR="$(property creator)" DATE="$(property date)"
PART="$(property isPartOf)" RELATION="$(property relation)" IDENTIFIER="$(property identifier)" RIGHTS="$(property rights)" NOTE="$(property provenance)"
number() { php -r 'echo json_decode(stream_get_contents(STDIN), true)["o:id"];'; }
add() { curl -fsS -H "content-type: application/json" -d "$2" "$URL/api/$1?key_identity=q&key_credential=q"; }
value() { echo "\"$1\":[{\"type\":\"literal\",\"property_id\":$2,\"@value\":\"$3\",\"is_public\":$4}]"; }
SET="$(add item_sets "{\"o:is_public\":false,$(value dcterms:title "$TITLE" "$CANARY set" true)}" | number)"
to() { echo "{\"type\":\"resource:$1\",\"property_id\":$2,\"value_resource_id\":$3}"; }
TITLES="$(value dcterms:title "$TITLE" "$CANARY name" false)"
OPEN="$(add item_sets "{\"o:is_public\":true,${TITLES%]},{\"type\":\"literal\",\"property_id\":$TITLE,\"@value\":\"Open\"}]}" | number)"
item() { # NUMBER TITLE PUBLIC [LINKS]
    echo "{\"o:is_public\":$3,\"o:item_set\":[{\"o:id\":$SET},{\"o:id\":$OPEN}],$(value dcterms:title "$TITLE" "$2" true)"
    echo ",$(value dcterms:creator "$CREATOR" "Martin$1, Anne" true),$(value dcterms:date "$DATE" "190$1" true)"
    echo ",$(value dcterms:identifier "$IDENTIFIER" "Q.$1" true),$(value dcterms:rights "$RIGHTS" "Droits Q.$1" true)"
    echo ",$(value dcterms:provenance "$NOTE" "$CANARY note" false)${4:-}}"
}
A="$(add items "$(item 1 "$ONE" true)" | number)" B="$(add items "$(item 2 "$TWO" true)" | number)"
C="$(add items "$(item 3 "$THREE" true)" | number)"
D="$(add items "$(item 4 "$CANARY" false)" | number)"
LINKS=",\"dcterms:isPartOf\":[$(to itemset "$PART" "$SET"),$(to itemset "$PART" "$OPEN")]"
LINKS+=",\"dcterms:relation\":[$(to item "$RELATION" "$D"),$(to item "$RELATION" "$B")]"
curl -fsS -o /dev/null -X PATCH -H "content-type: application/json" -d "$(item 1 "$ONE" true "$LINKS")" \
    "$URL/api/items/$A?key_identity=q&key_credential=q"
later URL SET OPEN LINKS TITLE CREATOR DATE IDENTIFIER RIGHTS NOTE CANARY CHANGED A B C value item <<'SH'
AT="$URL/api/items" KEY="key_identity=q&key_credential=q"
send() { curl -fsS -X PATCH -H "content-type: application/json" -d "$2" "$AT/$1?$KEY"; }
send "$A" "$(item 1 "$CHANGED" true "$LINKS")"
send "$B" '{"o:is_public":false}'
# 4.1.1 deletes, then fails to describe what is gone.
curl -sS -o /dev/null -X DELETE "$AT/$C?$KEY"
[ "$(curl -sS -o /dev/null -w "%{http_code}" "$AT/$C?$KEY")" = 404 ]
SH
tell "SILENE_Q_URL=$URL/"
