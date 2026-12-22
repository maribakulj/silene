#!/usr/bin/env bash
# piwigo.sh VERSION: from the official archive, on PHP and MariaDB. The hidden
# photo is in a private album, and a public one is in it as well.
source "$(dirname "$0")/common.sh"
VERSION="$1" PORT="${SILENE_Q_PORT:-8451}"
URL="http://127.0.0.1:$PORT"
fetch "https://piwigo.org/download/dlcounter.php?code=$VERSION" "piwigo-$VERSION.zip"
rm -rf "$WORK/piwigo"
unzip -qo "$ARCHIVES/piwigo-$VERSION.zip" -d "$WORK"
database piwigo
serve_php "$WORK/piwigo" "$PORT"
wait_for "$URL/install.php"
PASSWORD="$(head -c 12 /dev/urandom | od -An -tx1 | tr -d ' \n')"
curl -fsS -o "$WORK/install.html" "$URL/install.php?language=en_UK" \
    -d "dbhost=$SILENE_Q_DB_HOST" -d dbuser=silene -d "dbpasswd=$SILENE_Q_DB_PASSWORD" -d dbname=piwigo -d prefix=piwigo_ \
    -d admin_name=admin -d "admin_pass1=$PASSWORD" -d "admin_pass2=$PASSWORD" -d admin_mail=q@example.org -d install=Start
call() { curl -fsS -b "$WORK/jar" -c "$WORK/jar" "$URL/ws.php?format=json" "$@"; }
call -d method=pwg.session.login -d username=admin -d "password=$PASSWORD" >/dev/null
number() { php -r '$r=json_decode(stream_get_contents(STDIN), true)["result"]; echo $r["id"] ?? $r["image_id"] ?? $r["pwg_token"];'; }
TOKEN="$(call -d method=pwg.session.getStatus | number)"
album() { call -d method=pwg.categories.add --data-urlencode "name=$1" -d "status=$2" -d "pwg_token=$TOKEN" | number; }
OPEN="$(album "Open" public)" CLOSED="$(album "$CANARY album" private)"
add() {
    php -r '$i=imagecreatetruecolor(300,200); imagefill($i,0,0,imagecolorallocate($i,rand(0,255),rand(0,255),$argv[2]*9)); imagejpeg($i,$argv[1]);' "$WORK/$3.jpg" "$3"
    local id
    id="$(call -F method=pwg.images.addSimple -F "image=@$WORK/$3.jpg" -F "category=$2" -F "name=$1" -F "author=Martin$3, Anne" | number)"
    call -d method=pwg.images.setInfo -d "image_id=$id" -d "date_creation=190$3-05-01" >/dev/null
    echo "$id"
}
A="$(add "$ONE" "$OPEN" 1)" B="$(add "$TWO" "$OPEN" 2)" C="$(add "$THREE" "$OPEN" 3)"
add "$CANARY" "$CLOSED" 4
# What was just sent waits there until somebody looks.
call -d method=pwg.images.emptyLounge >/dev/null
call -d method=pwg.images.setInfo -d "image_id=$A" --data-urlencode "categories=$OPEN;$CLOSED" \
    -d multiple_value_mode=replace >/dev/null
later URL WORK TOKEN CLOSED CHANGED A B C call <<'SH'
call -d method=pwg.images.setInfo -d "image_id=$A" -d "name=$CHANGED" -d single_value_mode=replace
call -d method=pwg.images.setInfo -d "image_id=$B" -d "categories=$CLOSED" -d multiple_value_mode=replace
call -d method=pwg.images.delete -d "image_id=$C" -d "pwg_token=$TOKEN"
SH
tell "SILENE_Q_URL=$URL/"
