#!/usr/bin/env bash
# archivesspace.sh VERSION [SOLR]: from its release, on Solr and MariaDB (its
# OAI-PMH service fails on the database it comes with). Hidden: an unpublished finding aid, an unpublished part and
# an unpublished note of a published one.
source "$(dirname "$0")/common.sh"
VERSION="$1" SOLR="${2:-9.11.0}" PORT="${SILENE_Q_PORT:-8481}"
URL="http://127.0.0.1:$PORT"
export JAVA_TOOL_OPTIONS="" _JAVA_OPTIONS=""
fetch "https://github.com/archivesspace/archivesspace/releases/download/v$VERSION/archivesspace-v$VERSION.zip" "archivesspace-$VERSION.zip"
# Whole: its order of titles needs a module that the slim archive leaves out.
# The mirror keeps the last versions only, the archive is slow.
fetch "https://dlcdn.apache.org/solr/solr/$SOLR/solr-$SOLR.tgz" "solr-$SOLR.tgz" ||
    fetch "https://archive.apache.org/dist/solr/solr/$SOLR/solr-$SOLR.tgz" "solr-$SOLR.tgz"
rm -rf "$WORK/archivesspace" "$WORK/solr" && mkdir "$WORK/solr"
unzip -qo "$ARCHIVES/archivesspace-$VERSION.zip" -d "$WORK"
tar --no-same-owner -xzf "$ARCHIVES/solr-$SOLR.tgz" -C "$WORK/solr" --strip-components=1

# Its licence keeps this one out of the release.
fetch https://repo1.maven.org/maven2/com/mysql/mysql-connector-j/8.4.0/mysql-connector-j-8.4.0.jar "mysql-connector-j-8.4.0.jar"
cp "$ARCHIVES/mysql-connector-j-8.4.0.jar" "$WORK/archivesspace/lib/"
database archivesspace

mkdir -p "$WORK/solr/server/solr/archivesspace/conf"
cp "$WORK"/archivesspace/solr/* "$WORK/solr/server/solr/archivesspace/conf/"
SOLR_MODULES=analysis-extras "$WORK/solr/bin/solr" start --force -p $((PORT + 9)) >"$WORK/solr.log" 2>&1
curl -fsS "http://127.0.0.1:$((PORT + 9))/solr/admin/cores?action=CREATE&name=archivesspace&instanceDir=archivesspace" >>"$WORK/solr.log"

cat >"$WORK/archivesspace/config/config.rb" <<RUBY
AppConfig[:solr_url] = "http://127.0.0.1:$((PORT + 9))/solr/archivesspace"
AppConfig[:db_url] = "jdbc:mysql://$SILENE_Q_DB_HOST:3306/archivesspace?useUnicode=true&characterEncoding=UTF-8&user=silene&password=$SILENE_Q_DB_PASSWORD&useSSL=false&allowPublicKeyRetrieval=true"
AppConfig[:backend_url] = "http://127.0.0.1:$((PORT + 1))"
AppConfig[:public_url] = "http://127.0.0.1:$((PORT + 2))"
AppConfig[:oai_url] = "http://127.0.0.1:$((PORT + 3))"
AppConfig[:indexer_url] = "http://127.0.0.1:$((PORT + 4))"
AppConfig[:public_proxy_url] = "$URL"
AppConfig[:oai_proxy_url] = "$URL/oai"
AppConfig[:enable_frontend] = false
AppConfig[:enable_docs] = false
AppConfig[:pui_indexing_frequency_seconds] = 5
AppConfig[:solr_indexing_frequency_seconds] = 5
RUBY
chmod +x "$WORK"/archivesspace/archivesspace.sh "$WORK"/archivesspace/scripts/*.sh
"$WORK/archivesspace/scripts/setup-database.sh" >"$WORK/database.log" 2>&1
ASPACE_JAVA_XMX="-Xmx1500m" keep archivesspace "$WORK/archivesspace/archivesspace.sh"
wait_for "http://127.0.0.1:$((PORT + 1))/" 400
wait_for "http://127.0.0.1:$((PORT + 2))/" 200
# Both under one address, as its manual says to do.
keep front python3 -I "$HERE/front.py" "$PORT" "/oai=$((PORT + 3))" "/=$((PORT + 2))"
export CANARY ONE TWO THREE
python3 -I "$HERE/archivesspace.py" "http://127.0.0.1:$((PORT + 1))"
wait_for "$URL/"
later CHANGED HERE URL PORT say shows <<'SH'
export CHANGED CANARY=
python3 -I "$HERE/archivesspace.py" "http://127.0.0.1:$((PORT + 1))" later
shows "$URL/oai?verb=ListRecords&metadataPrefix=oai_ead" "$CHANGED"
SH
tell "SILENE_Q_URL=$URL/"
