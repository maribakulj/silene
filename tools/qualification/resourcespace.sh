#!/usr/bin/env bash
# resourcespace.sh VERSION: from the publisher's repository, on PHP and
# MariaDB. Hidden: a confidential resource and one not yet reviewed.
source "$(dirname "$0")/common.sh"
VERSION="$1" PORT="${SILENE_Q_PORT:-8471}"
URL="http://127.0.0.1:$PORT"
SITE="$WORK/site"
if [ ! -d "$SITE" ]; then
    say "exporting $VERSION (some minutes)"
    rm -rf "$SITE.part"
    svn export -q --non-interactive "https://svn.resourcespace.com/svn/rs/releases/$VERSION" "$SITE.part"
    mv "$SITE.part" "$SITE"
fi
database resourcespace
sql resourcespace -e "CREATE TABLE sysvars (name VARCHAR(50) PRIMARY KEY, value TEXT NULL);
    INSERT INTO sysvars VALUES ('upgrade_system_level', 999)"
secret() { head -c 16 /dev/urandom | od -An -tx1 | tr -d ' \n'; }
mkdir -p "$SITE/filestore"
cat >"$SITE/include/config.php" <<PHP
<?php
\$mysql_server = '$SILENE_Q_DB_HOST';
\$mysql_username = 'silene';
\$mysql_password = '$SILENE_Q_DB_PASSWORD';
\$mysql_db = 'resourcespace';
\$mysql_charset = 'utf8mb4';
\$baseurl = '$URL';
\$scramble_key = '$(secret)';
\$api_scramble_key = '$(secret)';
\$storagedir = '$SITE/filestore';
\$storageurl = '$URL/filestore';
\$home_dash = false;
PHP
export CANARY SITE ONE TWO THREE
KEY="$(php -d error_reporting=0 "$HERE/resourcespace.php" 2>"$WORK/seed.log" | tail -1)"
serve_php "$SITE" "$PORT"
wait_for "$URL/login.php"
later SITE CHANGED HERE <<'SH'
export SITE CHANGED
php -d error_reporting=0 "$HERE/resourcespace.php" later
SH
tell "SILENE_Q_URL=$URL/" "SILENE_Q_USER=silene" "SILENE_Q_KEY=$KEY"
