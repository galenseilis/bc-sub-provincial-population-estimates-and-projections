#!/usr/bin/env bash
# Stop, disable, and remove the bc-pop systemd user units installed by
# setup-systemd.sh. Idempotent: safe to re-run after the units are gone.
#
# Usage: ./scripts/shutdown-systemd.sh

set -euo pipefail

SERVICE_NAME="bc-pop-pull.service"
TIMER_NAME="bc-pop-pull.timer"
UNIT_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"

for unit in "$TIMER_NAME" "$SERVICE_NAME"; do
    if systemctl --user list-unit-files "$unit" --no-legend | grep -q "$unit"; then
        systemctl --user stop "$unit" 2>/dev/null || true
        systemctl --user disable "$unit" 2>/dev/null || true
        rm -f "$UNIT_DIR/$unit"
    else
        echo "$unit not installed; nothing to do"
    fi
done

systemctl --user daemon-reload

if systemctl --user list-units --all "$SERVICE_NAME" --no-legend | grep -q "$SERVICE_NAME"; then
    echo "warning: $SERVICE_NAME still known to systemd" >&2
else
    echo "bc-pop systemd units removed"
fi