#!/bin/sh
# In a container of a distribution: the package installs, runs without any
# desktop library, keeps its data over an upgrade, and leaves.
set -eux
say() { set +x; echo "== $*"; set -x; }
packages=/silene/all
if command -v apt-get; then
    apt-get update -qq
    install() { apt-get install -y --no-install-recommends "$packages/silene-$1-linux-x64.deb"; }
    remove() { apt-get purge -y silene; }
elif command -v dnf; then
    install() { dnf install -y "$packages/silene-$1-linux-x64.rpm"; }
    remove() { dnf remove -y silene; }
else
    install() { zypper --non-interactive install --allow-unsigned-rpm "$packages/silene-$1-linux-x64.rpm"; }
    remove() { zypper --non-interactive remove silene; }
fi

say "Install"
install "$VERSION"
silene --version
ldd /usr/bin/silene
if ldd /usr/bin/silene | grep -iE 'gtk|dbus|x11|wayland'; then exit 1; fi
silene doctor

say "Serve"
export SILENE_DATA=/srv/silene SILENE_LANGUAGE=en
silene serve >/tmp/said &
for _ in 1 2 3 4 5 6 7 8 9 10; do silene status && break; sleep 1; done
grep -E '^First code, valid once.*: [0-9A-Z-]{23}$' /tmp/said
silene open --print | grep -E '^http://127.0.0.1:7453/enter\?code=[0-9A-Z-]{23}$'
silene backup /tmp/backup.zip
silene quit
wait
if silene status; then exit 1; fi

say "Upgrade"
echo 'language = "fr"' >"$SILENE_DATA/preferences.toml"
install "$NEXT"
silene --version | grep "$NEXT"
grep fr "$SILENE_DATA/preferences.toml"
silene restore /tmp/backup.zip
# A backup brings no setting of the computer.
grep fr "$SILENE_DATA/preferences.toml"

say "Remove"
remove
test ! -e /usr/bin/silene
test -d "$SILENE_DATA"
