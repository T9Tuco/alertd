#!/bin/bash
set -euo pipefail
install -m 755 target/release/alertd /usr/local/bin/alertd
install -d -m 700 /etc/alertd
[ -f /etc/alertd/config.toml ] || install -m 600 deploy/config.example.toml /etc/alertd/config.toml
install -m 644 deploy/alertd.service /etc/systemd/system/alertd.service
systemctl daemon-reload
systemctl enable --now alertd
systemctl restart alertd
