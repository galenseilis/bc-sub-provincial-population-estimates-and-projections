#!/usr/bin/env bash
# Install a user systemd unit that runs the bc-pop pipeline (pull -> long -> plot)
# on a schedule. Idempotent: safe to re-run.
#
# Usage: ./scripts/setup-systemd.sh
#
# Creates ~/.config/systemd/user/bc-pop-pull.{service,timer} pointing at this
# repo's release binary and enables + starts the timer.

set -euo pipefail

REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
UNIT_DIR="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
SERVICE_NAME="bc-pop-pull.service"
TIMER_NAME="bc-pop-pull.timer"
BIN_PATH="$REPO_DIR/target/release/bc-pop"
DATA_DIR="$REPO_DIR/data"
PLOT_FORMAT="${BC_POP_PLOT_FORMAT:-svg}"

mkdir -p "$UNIT_DIR"

if [[ ! -x "$BIN_PATH" ]]; then
    echo "building release binary (first run)…"
    cargo build --release --manifest-path "$REPO_DIR/Cargo.toml"
fi
if [[ ! -x "$BIN_PATH" ]]; then
    echo "error: failed to build $BIN_PATH" >&2
    exit 1
fi

cat > "$UNIT_DIR/$SERVICE_NAME" <<EOF
[Unit]
Description=BC sub-provincial population estimates and projections pipeline (bc-pop)
After=network-online.target
Wants=network-online.target

[Service]
Type=oneshot
WorkingDirectory=$REPO_DIR
ExecStart=$BIN_PATH pipeline --data-dir $DATA_DIR --format $PLOT_FORMAT
EOF

cat > "$UNIT_DIR/$TIMER_NAME" <<EOF
[Unit]
Description=Daily run of the bc-pop pipeline

[Timer]
OnCalendar=*-*-* 03:00:00
Persistent=true

[Install]
WantedBy=timers.target
EOF

systemctl --user daemon-reload
systemctl --user enable --now "$TIMER_NAME"
systemctl --user enable "$SERVICE_NAME"

echo "installed: $UNIT_DIR/$SERVICE_NAME and $UNIT_DIR/$TIMER_NAME"
systemctl --user list-timers "$TIMER_NAME" --no-pager
echo
echo "to run once now:    systemctl --user start $SERVICE_NAME"
echo "to uninstall:       ./scripts/shutdown-systemd.sh"
echo "note: a long-running login session is not required if linger is enabled:"
echo "      loginctl enable-linger \$(whoami)"