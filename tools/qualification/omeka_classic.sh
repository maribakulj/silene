#!/usr/bin/env bash
# omeka_classic.sh VERSION: from the official archive, on PHP and MariaDB,
# with its interface enabled. Hidden too: the collection the items are in.
source "$(dirname "$0")/common.sh"
VERSION="$1" PORT="${SILENE_Q_PORT:-8441}"
URL="http://127.0.0.1:$PORT"
fetch "https://github.com/omeka/Omeka/releases/download/v$VERSION/omeka-$VERSION.zip" "omeka-$VERSION.zip"
rm -rf "$WORK"/omeka-*/
unzip -qo "$ARCHIVES/omeka-$VERSION.zip" -d "$WORK"
SITE="$WORK/omeka-$VERSION"
database omeka
cat >"$SITE/db.ini" <<INI
[database]
host = "$SILENE_Q_DB_HOST"
username = "silene"
password = "$SILENE_Q_DB_PASSWORD"
dbname = "omeka"
prefix = "omeka_"
charset = "utf8mb4"
INI
serve_php "$SITE" "$PORT"
wait_for "$URL/install/install.php"
PASSWORD="$(head -c 12 /dev/urandom | od -An -tx1 | tr -d ' \n')"
curl -fsS -o "$WORK/install.html" "$URL/install/install.php" \
    -d username=admin -d "password=$PASSWORD" -d "password_confirm=$PASSWORD" \
    -d super_email=q@example.org -d administrator_email=q@example.org --data-urlencode "site_title=Silene Q" \
    -d description= -d copyright= -d author= -d tag_delimiter=, -d fullsize_constraint=800 \
    -d thumbnail_constraint=200 -d square_thumbnail_constraint=200 -d per_page_admin=10 -d per_page_public=10 \
    -d show_empty_elements=0 -d path_to_convert= -d install_submit=Install
sql omeka -e "UPDATE omeka_options SET value='1' WHERE name='api_enable'; INSERT INTO omeka_options (name, value) SELECT 'api_enable','1' WHERE NOT EXISTS (SELECT 1 FROM omeka_options WHERE name='api_enable'); INSERT INTO omeka_keys (user_id, label, \`key\`, ip, accessed) VALUES (1,'q','q',NULL,NULL)"
element() { sql omeka -N -e "SELECT e.id FROM omeka_elements e JOIN omeka_element_sets s ON s.id=e.element_set_id WHERE s.name='Dublin Core' AND e.name='$1'"; }
TITLE="$(element Title)" CREATOR="$(element Creator)" DATE="$(element Date)" IDENTIFIER="$(element Identifier)" RIGHTS="$(element Rights)"
text() { echo "{\"html\":false,\"text\":\"$2\",\"element\":{\"id\":$1}}"; }
item() { # NUMBER TITLE PUBLIC
    echo "{\"public\":$3,\"collection\":{\"id\":$COLLECTION},\"element_texts\":[$(text "$TITLE" "$2"),$(text "$CREATOR" "Martin$1, Anne"),$(text "$DATE" "190$1")"
    echo ",$(text "$IDENTIFIER" "Q.$1"),$(text "$RIGHTS" "Droits Q.$1")]}"
}
make() { curl -fsS -H "content-type: application/json" -d "$2" "$URL/api/$1?key=q" | php -r 'echo json_decode(stream_get_contents(STDIN), true)["id"];'; }
COLLECTION="$(make collections "{\"public\":false,\"element_texts\":[$(text "$TITLE" "$CANARY set")]}")"
add() { make items "$(item "$@")"; }
A="$(add 1 "$ONE" true)" B="$(add 2 "$TWO" true)" C="$(add 3 "$THREE" true)"
add 4 "$CANARY" false
later URL COLLECTION TITLE CREATOR DATE IDENTIFIER RIGHTS CHANGED TWO A B C text item <<'SH'
send() { curl -fsS -X "$1" -H "content-type: application/json" -d "$3" "$URL/api/items/$2?key=q"; }
send PUT "$A" "$(item 1 "$CHANGED" true)"
send PUT "$B" "$(item 2 "$TWO" false)"
send DELETE "$C" ""
SH
tell "SILENE_Q_URL=$URL/"
