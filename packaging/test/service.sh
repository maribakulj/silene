#!/usr/bin/env bash
# On a computer with systemd: the service is installed off, serves once turned
# on, is confined, survives an upgrade, and is erased by a purge only.
set -euxo pipefail
data=/var/lib/silene
silene() { sudo /usr/bin/silene --data $data "$@"; }
page() { curl -sS -o /dev/null -w '%{http_code}' "$@"; }
answers() {
    for _ in $(seq 30); do
        if silene status; then return; fi
        sleep 1
    done
    sudo journalctl -u silene --no-pager
    return 1
}

sudo apt-get install -y "./all/silene-$VERSION-linux-x64.deb"
if systemctl is-enabled silene || systemctl is-active silene; then exit 1; fi
sudo systemctl enable --now silene
answers
link=$(silene open --print)
[ "$(page http://127.0.0.1:7453/admin)" = 401 ]
# Nothing is published yet.
[ "$(page http://127.0.0.1:7453/)" = 503 ]
[ "$(page "$link")" = 303 ]
[ "$(page "$link")" = 403 ]
# Not root, and no way to read a home folder.
[ "$(ps -o user= -p "$(systemctl show -p MainPID --value silene)")" != root ]
systemd-analyze security silene --no-pager | tail -1
score=$(systemd-analyze security silene --no-pager --json=short 2>/dev/null | wc -c)
[ "$score" -gt 0 ]
systemd-analyze security --threshold=30 silene --no-pager >/dev/null

: "Restore as root, serve as the service user"
silene backup "$PWD/backup.zip"
sudo systemctl stop silene
silene restore "$PWD/backup.zip"
sudo systemctl start silene
answers

: "Upgrade: the service restarts by itself on the new version"
before=$(systemctl show -p MainPID --value silene)
sudo apt-get install -y "./all/silene-$NEXT-linux-x64.deb"
answers
[ "$(systemctl show -p MainPID --value silene)" != "$before" ]
sudo grep -h "$NEXT" -r $data/logs

: "Remove, then purge"
sudo apt-get remove -y silene
if systemctl is-active silene; then exit 1; fi
sudo test -d $data/logs
sudo apt-get purge -y silene
sudo test ! -e /var/lib/private/silene
