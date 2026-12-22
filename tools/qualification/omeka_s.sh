#!/usr/bin/env bash
# omeka_s.sh VERSION: from the official archive, on PHP and MariaDB. Hidden
# too: a value of a public item, and an item set.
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
TITLE="$(property title)" NOTE="$(property provenance)"
add() { curl -fsS -H "content-type: application/json" -d "$2" "$URL/api/$1?key_identity=q&key_credential=q"; }
value() { echo "\"$1\":[{\"type\":\"literal\",\"property_id\":$2,\"@value\":\"$3\",\"is_public\":$4}]"; }
SET="$(add item_sets "{\"o:is_public\":false,$(value dcterms:title "$TITLE" "$CANARY set" true)}" | php -r 'echo json_decode(stream_get_contents(STDIN), true)["o:id"];')"
for n in 1 2 3; do
    add items "{\"o:is_public\":true,\"o:item_set\":[{\"o:id\":$SET}],$(value dcterms:title "$TITLE" "Silene visible $n" true),$(value dcterms:provenance "$NOTE" "$CANARY note" false)}" >/dev/null
done
add items "{\"o:is_public\":false,$(value dcterms:title "$TITLE" "$CANARY" true)}" >/dev/null
tell "SILENE_Q_URL=$URL/"
