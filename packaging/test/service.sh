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
codes() { sudo journalctl -u silene --no-pager | grep -cE ': [0-9A-Z]{5}(-[0-9A-Z]{5}){3}$' || true; }
[ "$(codes)" = 1 ]
link=$(silene open --print)
[ "$(page http://127.0.0.1:7453/admin)" = 401 ]
# Nothing is published yet.
[ "$(page http://127.0.0.1:7453/)" = 503 ]
[ "$(page "$link")" = 303 ]
[ "$(page "$link")" = 403 ]
# Someone has come in: the journal, which others read, gives no more codes.
sudo systemctl restart silene
answers
[ "$(codes)" = 1 ]
sudo grep "open files" "/proc/$(systemctl show -p MainPID --value silene)/limits" | grep 4096
# Not root, and no way to read a home folder.
[ "$(ps -o user= -p "$(systemctl show -p MainPID --value silene)")" != root ]
systemd-analyze security silene --no-pager | tail -1
score=$(systemd-analyze security silene --no-pager --json=short 2>/dev/null | wc -c)
[ "$score" -gt 0 ]
systemd-analyze security --threshold=30 silene --no-pager >/dev/null

: "The ports of the web, without root"
settings=/etc/silene/config.toml
sudo mv $settings $settings.aside
for port in 80 443; do
    echo "port = $port" | sudo tee $settings
    sudo systemctl restart silene
    answers
    [ "$(page "http://127.0.0.1:$port/healthz")" = 200 ]
done
sudo mv $settings.aside $settings
sudo systemctl restart silene
answers

: "The measurements, with a key that the service gets from root"
key=$(openssl rand -hex 32)
sudo install -m 600 /dev/stdin /etc/silene/metrics.key <<<"$key"
unit=/etc/systemd/system/silene.service.d
sudo mkdir $unit
printf '[Service]\nLoadCredential=metrics:/etc/silene/metrics.key\n' | sudo tee $unit/metrics.conf
sudo cp $settings $settings.aside
printf 'metrics = "127.0.0.1:9464"\nmetrics_key_file = "/run/credentials/silene.service/metrics"\n' |
    sudo tee -a $settings
sudo systemctl daemon-reload
sudo systemctl reset-failed silene
sudo systemctl restart silene
answers
[ "$(page http://127.0.0.1:9464/metrics)" = 404 ]
[ "$(page -H "Authorization: Bearer $key" http://127.0.0.1:9464/metrics)" = 200 ]
[ "$(page -H "Authorization: Bearer $key" http://127.0.0.1:7453/metrics)" != 200 ]
sudo mv $settings.aside $settings
sudo rm -r $unit /etc/silene/metrics.key
sudo systemctl daemon-reload
sudo systemctl restart silene
answers

: "A folder where a software leaves its exports, read by its group alone"
exports=/srv/silene-exports
sudo groupadd silene-exports
sudo install -d -m 750 -g silene-exports $exports $exports/objets
printf 'Inventaire;Titre\n1;Le Port\n' |
    sudo install -m 640 -g silene-exports /dev/stdin $exports/objets/notices.csv
sudo cp $settings $settings.aside
{ echo "folders = [\"$exports\"]"; sudo cat $settings.aside; } | sudo tee $settings
# What the page says of a folder: "1" when it counts one file in it.
offered() {
    local jar
    jar=$(mktemp)
    curl -sS -o /dev/null -c "$jar" "$(silene open --print)"
    curl -sS -b "$jar" -H 'Accept-Language: en' -G --data-urlencode "at=$1" \
        http://127.0.0.1:7453/admin/folder | grep -c '1 file directly in this folder' || true
    rm "$jar"
}
sudo systemctl reset-failed silene
sudo systemctl restart silene
answers
[ "$(offered $exports/objets)" = 0 ]
sudo mkdir $unit
printf '[Service]\nSupplementaryGroups=silene-exports\n' | sudo tee $unit/exports.conf
sudo systemctl daemon-reload
sudo systemctl restart silene
answers
[ "$(offered $exports/objets)" = 1 ]
[ "$(offered /etc/silene)" = 0 ]
sudo mv $settings.aside $settings
sudo rm -r $unit $exports
sudo systemctl daemon-reload
sudo systemctl reset-failed silene
sudo systemctl restart silene
answers

: "Restore as root, serve as the service user"
silene backup "$PWD/backup.zip"
sudo systemctl stop silene
[ "$(sudo stat -c %u backup.zip)" = 0 ]

: "Whoever holds the service leads root nowhere"
secret=/root/silene-secret
sudo mkdir $secret
echo CANARY | sudo tee $secret/file
sudo mkdir -p $data/uploads/objects
sudo ln -s $secret/file $data/uploads/objects/notices.csv
if silene backup --files "$PWD/stolen.zip"; then
    if unzip -p stolen.zip | grep CANARY; then exit 1; fi
fi
sudo rm -r $data/uploads
sudo ln -s $secret/file $data/copy.zip.part
if silene backup $data/copy.zip; then exit 1; fi
[ "$(sudo cat $secret/file)" = CANARY ]
sudo rm -f $data/copy.zip.part
silene backup $data/backups/mine.zip
sudo mv $data/backups $data/backups-aside
sudo ln -s $secret $data/backups
if silene restore "$PWD/backup.zip"; then exit 1; fi
[ "$(sudo ls -A $secret)" = file ]
[ "$(sudo stat -c %u $secret $secret/file | sort -u)" = 0 ]
sudo rm $data/backups
sudo mv $data/backups-aside $data/backups
silene restore $data/backups/mine.zip
silene restore "$PWD/backup.zip"
# systemd counts the starts of the last ten seconds; nobody makes that many.
sudo systemctl reset-failed silene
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
