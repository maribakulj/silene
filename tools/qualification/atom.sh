#!/usr/bin/env bash
# atom.sh VERSION: from its repository, in the containers it describes.
# Hidden: a draft, and a description that visitors may not read.
source "$(dirname "$0")/common.sh"
VERSION="$1"
URL="http://127.0.0.1:63001"
git clone -q --depth 1 --branch "v$VERSION" https://github.com/artefactual/atom.git "$WORK/atom"
grep -q "const VERSION = '$VERSION';" "$WORK/atom/apps/qubit/config/qubitConfiguration.class.php"
mkdir -p "$WORK/seed"
cat >"$WORK/seed/records.csv" <<CSV
legacyId,parentId,identifier,title,levelOfDescription,scopeAndContent,publicationStatus,culture,accessConditions,eventActors,eventTypes,eventDates,eventStartDates,eventEndDates
1,,Q.1,$ONE,Fonds,Lettres,Published,en,Droits Q.1,"Martin1, Anne",Creation,1901,1901,1901
2,,Q.2,$TWO,Fonds,Lettres,Published,en,Droits Q.2,"Martin2, Anne",Creation,1902,1902,1902
3,,Q.3,$THREE,Fonds,Lettres,Published,en,Droits Q.3,"Martin3, Anne",Creation,1903,1903,1903
4,,Q.4,$CANARY draft,Fonds,$CANARY,Draft,en,Droits Q.4,"Martin4, Anne",Creation,1904,1904,1904
5,,Q.5,$CANARY closed,Fonds,$CANARY,Published,en,Droits Q.4,"Martin4, Anne",Creation,1904,1904,1904
CSV
# Without its status, a description falls back to a draft.
printf '%s\n' legacyId,identifier,title,publicationStatus,culture "1,Q.1,$CHANGED,Published,en" >"$WORK/seed/changed.csv"
cat >"$WORK/seed/seed.sql" <<'SQL'
UPDATE setting_i18n si JOIN setting s ON s.id = si.id SET si.value = '0' WHERE s.name = 'oai_authentication_enabled';
UPDATE setting_i18n si JOIN setting s ON s.id = si.id SET si.value = 'q' WHERE s.name = 'oai_repository_code';
UPDATE setting_i18n si JOIN setting s ON s.id = si.id SET si.value = '2' WHERE s.name = 'resumption_token_limit';
-- 98 is the group of visitors without an account.
INSERT INTO acl_permission (group_id, object_id, action, grant_deny, created_at, updated_at)
SELECT 98, target_id, 'read', 0, NOW(), NOW() FROM keymap
WHERE source_name = 'q' AND target_name = 'information_object' AND source_id = '5';
SQL
echo "; none" >"$WORK/seed/no-debugger.ini"
cat >"$WORK/seed/seed.sh" <<'SH'
set -euo pipefail
symfony() { php -d memory_limit=-1 /atom/src/symfony "$@"; }
if [ "$1" = install ]; then
    symfony tools:install --no-confirmation --database-host=percona --database-port=3306 --database-name=atom \
        --database-user=atom --database-password=atom_12345 --search-host=elasticsearch --search-port=9200 \
        --search-index=atom --site-title=Q --site-description=Q --site-base-url="$URL" \
        --admin-email=q@example.org --admin-username=silene-q --admin-password="$(head -c 12 /dev/urandom | base64)"
    symfony tools:atom-plugins add arOaiPlugin
    symfony csv:import /silene/records.csv --source-name=q --no-confirmation
elif [ "$1" = later ]; then
    symfony csv:import /silene/changed.csv --source-name=q --update=match-and-update --skip-unmatched --no-confirmation
    symfony tools:update-publication-status --no-confirm draft silene-visible-hautbois
    symfony tools:delete-description --no-confirmation silene-visible-clavecin
else
    symfony search:populate
    symfony cc
    echo flush_all >/dev/tcp/memcached/11211
fi
SH
cat >"$WORK/q.yml" <<YAML
volumes:
  atom_src:
services:
  atom:
    environment: [ATOM_DEVELOPMENT_MODE=off, NODE_ENV=production]
    volumes:
      - atom_src:/atom/src:rw
      - $WORK/seed/no-debugger.ini:/usr/local/etc/php/conf.d/docker-php-ext-xdebug.ini:ro
      - $WORK/seed:/silene:ro
  nginx:
    volumes: [atom_src:/atom/src:ro]
YAML
compose() { docker compose -p silene-atom -f "$WORK/atom/docker/docker-compose.dev.yml" -f "$WORK/q.yml" "$@"; }
compose up -d --build percona elasticsearch memcached atom nginx
wait_for "http://127.0.0.1:63002/_cluster/health" 180
db() { compose exec -T percona mysql --user=atom --password=atom_12345 atom "$@"; }
for _ in $(seq 1 60); do ! db -e "SELECT 1" >/dev/null 2>&1 || break; sleep 3; done
compose exec -T -e "URL=$URL" atom bash /silene/seed.sh install >&2
db <"$WORK/seed/seed.sql"
compose exec -T -e "URL=$URL" atom bash /silene/seed.sh index >&2
compose restart atom
wait_for "$URL/;oai?verb=Identify" 120
later WORK URL CHANGED compose say shows <<'SH'
compose exec -T atom bash /silene/seed.sh later >&2
shows "$URL/;oai?verb=ListRecords&metadataPrefix=oai_dc" "$CHANGED"
SH
tell "SILENE_Q_URL=$URL/"
