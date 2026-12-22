#!/bin/sh
set -e
if [ -d /run/systemd/system ]; then
    systemctl daemon-reload
fi
# Data are only erased when asked: "apt purge", never "apt remove" nor rpm.
if [ "$1" = purge ]; then
    rm -rf /var/lib/silene /var/lib/private/silene
fi
