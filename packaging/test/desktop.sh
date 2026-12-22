#!/usr/bin/env bash
# desktop.sh <command...>: runs it in a Linux desktop with a panel that shows
# icons and a browser, drawn in memory.
set -euo pipefail
if [ -z "${SILENE_TEST_DESKTOP:-}" ]; then
    sudo apt-get update -qq
    sudo apt-get install -y --no-install-recommends \
        dbus-x11 imagemagick fuse3 libglib2.0-bin libgtk-3-bin xdg-utils xfce4-notifyd xfce4-panel xvfb >/dev/null
    export SILENE_TEST_DESKTOP=1 XDG_CURRENT_DESKTOP=X-Generic
    # Chrome first shows its terms, which a test cannot accept for anyone.
    if [ -z "${BROWSER:-}" ]; then
        export BROWSER=firefox
        xdg-mime default firefox.desktop x-scheme-handler/http
    fi
    exec xvfb-run --auto-servernum --server-args "-screen 0 1280x900x24" dbus-run-session -- "$0" "$@"
fi
# A panel with the plugin that holds the icons, and nothing else.
xfconf-query --channel xfce4-panel --create --property /panels --type int --set 1 --force-array
xfconf-query --channel xfce4-panel --create --property /panels/panel-1/plugin-ids --type int --set 1 --force-array
xfconf-query --channel xfce4-panel --create --property /panels/panel-1/position --type string --set "p=6;x=0;y=0"
xfconf-query --channel xfce4-panel --create --property /panels/panel-1/length --type int --set 100
xfconf-query --channel xfce4-panel --create --property /plugins/plugin-1 --type string --set systray
xfce4-panel --disable-wm-check &
SILENE_TEST_NOTICES=$(mktemp)
export SILENE_TEST_NOTICES
dbus-monitor "interface='org.freedesktop.Notifications',member='Notify'" >"$SILENE_TEST_NOTICES" &
trap 'kill $(jobs -p)' EXIT
gdbus wait --session --timeout 60 org.kde.StatusNotifierWatcher
"$@"
