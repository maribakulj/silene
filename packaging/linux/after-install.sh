#!/bin/sh
set -e
if [ -d /run/systemd/system ]; then
    systemctl daemon-reload
    # Only if the administrator had started it.
    systemctl try-restart silene.service
fi
