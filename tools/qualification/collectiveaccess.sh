#!/usr/bin/env bash
# collectiveaccess.sh VERSION: Providence from its release archive, on PHP and
# MariaDB. Hidden too: an object related to a public one.
source "$(dirname "$0")/common.sh"
VERSION="$1" PORT="${SILENE_Q_PORT:-8431}"
URL="http://127.0.0.1:$PORT"
fetch "https://github.com/collectiveaccess/providence/releases/download/$VERSION/providence-$VERSION.zip" "providence-$VERSION.zip"
rm -rf "$WORK/unzipped" && unzip -qo "$ARCHIVES/providence-$VERSION.zip" -d "$WORK/unzipped"
CA="$(dirname "$(find "$WORK/unzipped" -maxdepth 3 -name setup.php-dist | head -1)")"
database ca
cat >"$CA/setup.php" <<PHP
<?php
define("__CA_DB_HOST__", '$SILENE_Q_DB_HOST');
define("__CA_DB_USER__", 'silene');
define("__CA_DB_PASSWORD__", '$SILENE_Q_DB_PASSWORD');
define("__CA_DB_DATABASE__", 'ca');
define("__CA_APP_DISPLAY_NAME__", "Silene Q");
define("__CA_ADMIN_EMAIL__", 'q@example.org');
define("__CA_AUTH_ADAPTER__", 'CaUsers');
date_default_timezone_set('UTC');
define("__CA_QUEUE_ENABLED__", 0);
define("__CA_DEFAULT_LOCALE__", "en_US");
define("__CA_USE_CLEAN_URLS__", 0);
define("__CA_APP_NAME__", "sileneq");
define("__CA_GOOGLE_MAPS_KEY__", "");
define('__CA_HC_INFO_KEY__', null);
define('__CA_CACHE_BACKEND__', 'file');
define("__CA_DB_USE_SSL__", false);
define('__CA_ALLOW_INSTALLER_TO_OVERWRITE_EXISTING_INSTALLS__', false);
define('__CA_STACKTRACE_ON_EXCEPTION__', false);
require(__DIR__."/app/helpers/post-setup.php");
PHP
mkdir -p "$CA/app/conf/local"
echo "graphql_services_enabled = 1" >"$CA/app/conf/local/app.conf"
say "installing (some minutes)"
(cd "$CA/support" && php -d memory_limit=-1 bin/caUtils install --profile-name=default \
    --admin-email=q@example.org) >"$WORK/install.log" 2>&1
export CA CANARY ONE TWO THREE CHANGED
php -d memory_limit=-1 "$HERE/collectiveaccess.php" >>"$WORK/install.log" 2>&1
serve_php "$CA" "$PORT"
wait_for "$URL/index.php"
later CA CANARY ONE TWO THREE CHANGED HERE <<'SH'
export CA CANARY ONE TWO THREE CHANGED
php -d memory_limit=-1 "$HERE/collectiveaccess.php" later
SH
tell "SILENE_Q_URL=$URL/" "SILENE_Q_USER=silene" "SILENE_Q_PASSWORD=Silene-q-1"
