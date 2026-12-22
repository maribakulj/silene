#!/usr/bin/env bash
# collectionspace.sh VERSION ELASTICSEARCH GATEWAY: built from its sources, as
# its own guide for Ubuntu says, with Java 21, ant and maven; the PostgreSQL of
# the machine; the public gateway at the commit GATEWAY, in the Java 8 that it
# is written for. Hidden: an object nobody published.
source "$(dirname "$0")/common.sh"
VERSION="$1" ES="$2" GATEWAY="$3"
SITE="http://127.0.0.1:8181" URL="http://127.0.0.1:8181/gateway/core"
SERVICES="http://127.0.0.1:8180/cspace-services"
fetch "https://s3-us-west-2.amazonaws.com/cs-public-shared-files/releases/$VERSION/cspace-server-$VERSION.tar.gz" "cspace-$VERSION.tgz"
fetch "https://artifacts.elastic.co/downloads/elasticsearch/elasticsearch-$ES-linux-x86_64.tar.gz" "elasticsearch-$ES.tgz"
# A later one refuses its project files, which name a library twice.
fetch "https://archive.apache.org/dist/maven/maven-3/3.9.11/binaries/apache-maven-3.9.11-bin.tar.gz" "maven-3.9.11.tgz"
mkdir -p "$WORK/es"
tar --no-same-owner -xzf "$ARCHIVES/cspace-$VERSION.tgz" -C "$WORK"
tar --no-same-owner -xzf "$ARCHIVES/elasticsearch-$ES.tgz" -C "$WORK/es" --strip-components=1
tar --no-same-owner -xzf "$ARCHIVES/maven-3.9.11.tgz" -C "$WORK"
export PATH="$WORK/apache-maven-3.9.11/bin:$PATH"
for name in services application; do
    git clone -q --depth 1 --branch "v$VERSION" "https://github.com/collectionspace/$name.git" "$WORK/$name"
done
git init -q "$WORK/gateway"
git -C "$WORK/gateway" fetch -q --depth 1 https://github.com/collectionspace/cspace-public-gateway.git "$GATEWAY"
git -C "$WORK/gateway" checkout -q FETCH_HEAD

# Both refuse to run as root, as one is in many containers.
AS_OTHER=()
[ "$(id -u)" != 0 ] || AS_OTHER=(unshare --user --map-user=1000)
PG="$(find /usr/lib/postgresql -mindepth 2 -maxdepth 2 -name bin | sort -V | tail -1)"
export DB_HOST=127.0.0.1 DB_PORT=5499 DB_CSADMIN_PASSWORD="$SILENE_Q_DB_PASSWORD" \
    DB_NUXEO_PASSWORD="$SILENE_Q_DB_PASSWORD" DB_CSPACE_PASSWORD="$SILENE_Q_DB_PASSWORD" \
    DB_READER_PASSWORD="$SILENE_Q_DB_PASSWORD" JDBC_URL_PARAMS="sslmode=disable"
"${AS_OTHER[@]}" "$PG/initdb" -D "$WORK/pg" -U csadmin -E UTF8 --locale=C.UTF-8 \
    --auth=scram-sha-256 --pwfile=<(echo "$SILENE_Q_DB_PASSWORD") >"$WORK/initdb.log"
keep postgres "${AS_OTHER[@]}" "$PG/postgres" -D "$WORK/pg" -p "$DB_PORT" \
    -c listen_addresses=127.0.0.1 -c unix_socket_directories= -c max_prepared_transactions=64
query() { PGPASSWORD="$SILENE_Q_DB_PASSWORD" "$PG/psql" -q -v ON_ERROR_STOP=1 -h 127.0.0.1 -p "$DB_PORT" -U csadmin "$@"; }
for _ in $(seq 1 30); do ! query -d postgres -c 'SELECT 1' >/dev/null 2>&1 || break; sleep 1; done
query -d template1 <<'SQL'
CREATE FUNCTION pg_catalog.text(integer) RETURNS text STRICT IMMUTABLE LANGUAGE SQL AS 'SELECT textin(int4out($1));';
CREATE CAST (integer AS text) WITH FUNCTION pg_catalog.text(integer) AS IMPLICIT;
CREATE FUNCTION pg_catalog.text(bigint) RETURNS text STRICT IMMUTABLE LANGUAGE SQL AS 'SELECT textin(int8out($1));';
CREATE CAST (bigint AS text) WITH FUNCTION pg_catalog.text(bigint) AS IMPLICIT;
SQL

printf '%s\n' "http.port: 9200" "discovery.type: single-node" "xpack.security.enabled: false" \
    "cluster.routing.allocation.disk.threshold_enabled: false" "ingest.geoip.downloader.enabled: false" \
    >"$WORK/es/config/elasticsearch.yml"
ES_JAVA_OPTS="-Xms512m -Xmx512m" keep elasticsearch "${AS_OTHER[@]}" "$WORK/es/bin/elasticsearch"

CATALINA_HOME="$(echo "$WORK"/apache-tomcat-*)"
export CATALINA_HOME CSPACE_JEESERVER_HOME="$CATALINA_HOME" CATALINA_PID="$WORK/tomcat.pid" \
    CATALINA_OPTS=-Xmx2g ANT_OPTS=-Xmx1524m MAVEN_OPTS=-Xmx1524m CSPACE_INSTANCE_ID=_default \
    JEE_PORT=8180 CSPACE_CORE_CREATE_DISABLED_OPT=false
build() { # FOLDER COMMAND…
    local folder="$1"; shift
    say "$folder: $*"
    (cd "$WORK/$folder" && "$@") >"$WORK/build.log" 2>&1 || { tail -n 80 "$WORK/build.log" >&2; exit 1; }
}
build services mvn -B -q clean install -DskipTests
build application mvn -B -q clean install -DskipTests
build services ant undeploy deploy
build services ant create_db import
sed -i 's/^elasticsearch.enabled=false/elasticsearch.enabled=true/' \
    "$CATALINA_HOME/nuxeo-server/config/nuxeo.properties"
wait_for "http://127.0.0.1:9200/_cluster/health?wait_for_status=yellow&timeout=5s" 180
keep tomcat "$CATALINA_HOME/bin/catalina.sh" run
AS=(-u admin@core.collectionspace.org:Administrator)
for _ in $(seq 1 120); do ! curl -fs -o /dev/null "${AS[@]}" "$SERVICES/systeminfo" || break; sleep 5; done
curl -fsS "${AS[@]}" "$SERVICES/systeminfo" >&2

JAVA_HOME="${JAVA_HOME_8_X64:?Java 8}" build gateway mvn -B -q clean package -DskipTests -Dpackaging=jar
SPRING_APPLICATION_JSON="$(jq -nc --arg services "$SERVICES" '{
    server: {port: 8181, contextPath: "/gateway"}, zuul: {routes: {
    "core-cspace-services": {path: "/core/cspace-services/**", url: $services,
        username: "reader@core.collectionspace.org", password: "reader"},
    "core-es": {path: "/core/es/**", url: "http://127.0.0.1:9200/nuxeo_default"}}}}')" \
    keep gateway "$JAVA_HOME_8_X64/bin/java" -jar "$WORK"/gateway/target/org.collectionspace.publicbrowser-*.jar

object() { # NUMBER TITLE PUBLISHED
    local public="<publishToList/>" # A field left out keeps its value.
    [ "$3" != yes ] || public="<publishToList><publishTo>urn:cspace:core.collectionspace.org:vocabularies:name(publishto):item:name(all)'All'</publishTo></publishToList>"
    cat <<XML
<document name="collectionobjects"><ns2:collectionobjects_common xmlns:ns2="http://collectionspace.org/services/collectionobject">
<objectNumber>Q.$1</objectNumber>$public
<titleGroupList><titleGroup><title>$2</title></titleGroup></titleGroupList>
<objectProductionPersonGroupList><objectProductionPersonGroup><objectProductionPerson>urn:cspace:core.collectionspace.org:personauthorities:name(person):item:name(Martin$1)'Martin$1, Anne'</objectProductionPerson></objectProductionPersonGroup></objectProductionPersonGroupList>
<objectProductionDateGroupList><objectProductionDateGroup><dateDisplayDate>190$1</dateDisplayDate><dateEarliestSingleYear>190$1</dateEarliestSingleYear></objectProductionDateGroup></objectProductionDateGroupList>
<rightsGroupList><rightsGroup><rightStatement>Droits Q.$1</rightStatement></rightsGroup></rightsGroupList>
</ns2:collectionobjects_common></document>
XML
}
ask() { # METHOD PATH [BODY]
    curl -fsS "${AS[@]}" -X "$1" -H "content-type: application/xml" ${3:+--data-binary "$3"} "$SERVICES/$2" "${@:4}"
}
make() { ask POST collectionobjects "$(object "$@")" -D - -o /dev/null | tr -d '\r' | sed -n 's|^[Ll]ocation: .*/||p'; }
FIRST="$(make 1 "$ONE" yes)" SECOND="$(make 2 "$TWO" yes)" THIRD="$(make 3 "$THREE" yes)"
make 4 "$CANARY" no >/dev/null
# published TITLE: waits until a visitor finds it.
published() {
    for _ in $(seq 1 60); do
        ! curl -fsS -H "content-type: application/json" -d '{"size":50}' "$URL/es/_search" | grep -qF "$1" || return 0
        sleep 1
    done
    say "not published: $1"
    return 1
}
wait_for "$SITE/gateway/core/es/_count" 180
published "$ONE"; published "$TWO"; published "$THREE"
later URL SERVICES AS CHANGED TWO FIRST SECOND THIRD object ask say published <<'SH'
ask DELETE "collectionobjects/$THIRD"
ask PUT "collectionobjects/$SECOND" "$(object 2 "$TWO" no)"
ask PUT "collectionobjects/$FIRST" "$(object 1 "$CHANGED" yes)"
published "$CHANGED"
SH
tell "SILENE_Q_URL=$URL"
