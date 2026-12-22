#!/usr/bin/env bash
# pmb.sh VERSION NUMBER: from the publisher's archive (its number on
# their forge), on PHP and MariaDB. The hidden record has a status that the
# public catalogue does not show, and the OAI source gives the others only.
source "$(dirname "$0")/common.sh"
VERSION="$1" PORT="${SILENE_Q_PORT:-8461}"
URL="http://127.0.0.1:$PORT"
fetch "https://forge.sigb.net/attachments/download/$2/pmb$VERSION.zip" "pmb-$VERSION.zip"
rm -rf "$WORK/www" && mkdir "$WORK/www" && unzip -qo "$ARCHIVES/pmb-$VERSION.zip" -d "$WORK/www"
database pmb
sql pmb -e "ALTER DATABASE pmb CHARACTER SET utf8 COLLATE utf8_unicode_ci"
serve_php "$WORK/www" "$PORT" -d max_input_vars=50000 -d max_execution_time=0 -d date.timezone=UTC
wait_for "$URL/pmb/tables/install.php"
curl -fsS -o "$WORK/install.html" "$URL/pmb/tables/install_rep.php" -d Submit=OK -d install_lang=fr_FR \
    -d "dbhost=$SILENE_Q_DB_HOST" -d usermysql=silene -d "passwdmysql=$SILENE_Q_DB_PASSWORD" -d dbnamedbhost=pmb \
    -d secretpass=silene-q-secret -d charset=utf-8 -d essential=1 -d thesaurus=aucun -d indexint=aucun
export CANARY ONE TWO THREE
OAI="$(python3 -I "$HERE/pmb.py" "$URL/pmb/" pmb "$WORK/www/pmb/admin/import")"
later CHANGED HERE URL OAI say shows <<'SH'
export CHANGED
python3 -I "$HERE/pmb.py" "$URL/pmb/" pmb later
# It gives each record from a copy, kept for one second as set up here.
shows "$OAI&verb=ListRecords&metadataPrefix=pmb_xml_unimarc" "$CHANGED"
SH
tell "SILENE_Q_URL=$OAI"
