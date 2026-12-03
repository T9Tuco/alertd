#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
bin=target/release/alertd
[ -f alertd ] && bin=alertd
install -m 755 "$bin" /usr/local/bin/alertd
install -d -m 700 /etc/alertd
[ -f /etc/alertd/config.toml ] || install -m 600 deploy/config.example.toml /etc/alertd/config.toml
install -m 644 deploy/alertd.service /etc/systemd/system/alertd.service
systemctl daemon-reload
systemctl enable --now alertd
systemctl restart alertd
