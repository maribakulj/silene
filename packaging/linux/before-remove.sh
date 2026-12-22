#!/bin/sh
set -e
# "remove" for a .deb, 0 for an .rpm; an upgrade says something else.
case "$1" in
remove | 0)
    if [ -d /run/systemd/system ]; then
        systemctl disable --now silene.service
    fi
    ;;
esac
