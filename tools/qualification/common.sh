# Shared by the scripts beside it. Each installs one version of one software
# in $WORK, puts three public records and one hidden record in it, and leaves
# in $WORK/env what tests/qualification.rs needs: with it, a script for later
# that changes the first of the three, hides the second and deletes the third.
set -euo pipefail

WORK="${SILENE_Q_WORK:?an empty directory outside the repository}"
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# Never in what the public sees.
CANARY="CANARY-7731"
# The three, by words found nowhere else, and what the first one becomes.
ONE="Silene visible violon" TWO="Silene visible hautbois" THREE="Silene visible clavecin"
CHANGED="Silene visible basson"
# Record N, from 1 to 4 with the hidden one, is by "MartinN, Anne", of the year
# 190N, under the number "Q.N", with the rights "Droits Q.N", for what the
# software has a place for. qualification.rs compares each of them.
mkdir -p "$WORK"

say() { printf '[%s] %s\n' "$(basename "$0")" "$*" >&2; }

# fetch URL NAME: leaves the archive in $ARCHIVES, kept from one run to the
# next, once it is the one archives.sha256 names.
ARCHIVES="${SILENE_Q_ARCHIVES:-$WORK}"
mkdir -p "$ARCHIVES"
fetch() {
    local file="$ARCHIVES/$2"
    [ -f "$file" ] || { say "downloading $1"; curl -fsSL --retry 5 -o "$file.part" "$1"; mv "$file.part" "$file"; }
    # No line for this name fails too.
    (cd "$ARCHIVES" && grep -F "  $2" "$HERE/archives.sha256" | sha256sum --check --quiet)
}

# wait_for URL [SECONDS]
wait_for() {
    for _ in $(seq 1 "${2:-120}"); do
        curl -fs -o /dev/null --max-time 5 "$1" && return 0
        sleep 1
    done
    say "no answer from $1"
    return 1
}

# keep NAME COMMAND…: runs a server that outlives this script.
keep() {
    local name="$1"; shift
    setsid nohup "$@" >"$WORK/$name.log" 2>&1 </dev/null &
    echo $! >"$WORK/$name.pid"
}

# tell NAME=VALUE…: for the tests.
tell() { printf '%s\n' "$@" >>"$WORK/env"; }

# later NAME… <<'SH': the script of the changes, with these variables and
# functions of now. It ends once the software shows them.
later() {
    {
        echo 'set -euo pipefail'
        for name in "$@"; do declare -p "$name" 2>/dev/null || declare -f "$name"; done
        cat
    } >"$WORK/later.sh"
    tell "SILENE_Q_LATER=$WORK/later.sh"
}

# shows URL TEXT [SECONDS]: waits until the page has it.
shows() {
    for _ in $(seq 1 "${3:-120}"); do
        # Kept first: grep would close the pipe on a page still coming.
        ! grep -qF "$2" <<<"$(curl -fsS --max-time 20 "$1")" || return 0
        sleep 1
    done
    say "$1 does not show $2"
    return 1
}

: "${SILENE_Q_DB_HOST:=127.0.0.1}" "${SILENE_Q_DB_PASSWORD:=silene-q}"

# database NAME: an empty one, for the user "silene" and SILENE_Q_DB_PASSWORD.
database() {
    MYSQL_PWD="$SILENE_Q_DB_PASSWORD" mysql --protocol=TCP -h "$SILENE_Q_DB_HOST" -u root <<SQL
DROP DATABASE IF EXISTS $1;
CREATE DATABASE $1 CHARACTER SET utf8mb4;
CREATE USER IF NOT EXISTS 'silene'@'%' IDENTIFIED BY '$SILENE_Q_DB_PASSWORD';
GRANT ALL PRIVILEGES ON $1.* TO 'silene'@'%';
SQL
}

sql() { MYSQL_PWD="$SILENE_Q_DB_PASSWORD" mysql --protocol=TCP -h "$SILENE_Q_DB_HOST" -u silene "$@"; }

rm -f "$WORK/env"

# serve_php FOLDER PORT [OPTION…]: every address that is not a file goes to index.php.
serve_php() {
    local folder="$1" port="$2"; shift 2
    cat >"$WORK/router.php" <<'PHP'
<?php
$root = $_SERVER['DOCUMENT_ROOT'];
$path = rawurldecode(parse_url($_SERVER['REQUEST_URI'], PHP_URL_PATH) ?: '/');
if (preg_match('#(\.ini$|/\.)#i', $path)) { http_response_code(403); return true; }
if (is_dir($root . $path) && is_file(rtrim($root . $path, '/') . '/index.php')) {
    $path = rtrim($path, '/') . '/index.php';
}
if ($path !== '/index.php' && is_file($root . $path)) {
    if (!str_ends_with($path, '.php')) { return false; }
    $script = $path;
} elseif (preg_match('#^(.+?\.php)(/.*)?$#', $path, $m) && is_file($root . $m[1])) {
    [$script, $_SERVER['PATH_INFO']] = [$m[1], $m[2] ?? ''];
} else {
    $script = '/index.php';
}
$_SERVER['SCRIPT_NAME'] = $_SERVER['PHP_SELF'] = $script;
$_SERVER['SCRIPT_FILENAME'] = $root . $script;
chdir(dirname($root . $script));
require $root . $script;
PHP
    PHP_CLI_SERVER_WORKERS=4 keep php php -d memory_limit=512M -d display_errors=0 \
        -d error_reporting=22527 "$@" -S "127.0.0.1:$port" -t "$folder" "$WORK/router.php"
    sleep 1
}
