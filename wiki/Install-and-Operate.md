# Install and Operate

a complete walkthrough for two proxmox nodes. every step is a block you can paste into a root shell. replace the example values first. repo: `https://github.com/T9Tuco/alertd`

what you need before you start:
- root ssh access to both nodes, and the nodes can reach each other on port 9877
- one discord webhook per channel you want (general, security, backup). one webhook for all three also works, see [Configuration](Configuration.md)
- about five minutes

## 1. create the webhooks
in discord: channel settings, integrations, webhooks, new webhook, copy the url. do this for `general`, `security` and `backup`. a webhook url is a password, never paste it anywhere public.

## 2. get the binary on node1
the easy way is the prebuilt release, a static x86_64 binary of about 2 MB with no dependencies. it runs on any linux distribution.
```
curl -fsSL -o /tmp/alertd.tar.gz https://github.com/T9Tuco/alertd/releases/latest/download/alertd-linux-x86_64.tar.gz
curl -fsSL -o /tmp/alertd.tar.gz.sha256 https://github.com/T9Tuco/alertd/releases/latest/download/alertd-linux-x86_64.tar.gz.sha256
(cd /tmp && sha256sum -c alertd.tar.gz.sha256)
tar -xzf /tmp/alertd.tar.gz -C /opt
mv /opt/alertd-linux-x86_64 /opt/alertd-src
```
the checksum line must print `OK`. the files end up in `/opt/alertd-src`, the same place the build from source uses, so the following steps are identical.

or build it yourself, for example to read the code first or to change something:
```
apt update && apt install -y build-essential pkg-config git curl openssl
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
. "$HOME/.cargo/env"
git clone https://github.com/T9Tuco/alertd.git /opt/alertd-src
cd /opt/alertd-src
cargo test --locked
cargo build --release --locked
```
the build takes about a minute. you only need one of the two ways on one machine, node2 gets a copy of the installed binary in step 6.

## 3. write the config on node1
set your values, then paste the whole block. it creates a random shared token and prints it, keep it for node2.
```
GENERAL='https://discord.com/api/webhooks/ID/TOKEN'
SECURITY='https://discord.com/api/webhooks/ID/TOKEN'
BACKUP='https://discord.com/api/webhooks/ID/TOKEN'
PEER_IP=192.168.1.12
PEER_NAME=node2
TOKEN=$(openssl rand -hex 24)
echo "token: $TOKEN"

install -d -m 700 /etc/alertd
(umask 077; cat > /etc/alertd/config.toml <<EOF
token = "$TOKEN"
peer = "http://$PEER_IP:9877"
peer_name = "$PEER_NAME"
check_backups = true

[webhooks]
general = "$GENERAL"
security = "$SECURITY"
backup = "$BACKUP"
EOF
)
chmod 600 /etc/alertd/config.toml
```
all other settings have defaults, see [Configuration](Configuration.md) for the full list.

## 4. install and start on node1
```
cd /opt/alertd-src
./deploy/install.sh
/usr/local/bin/alertd check-config
systemctl status alertd --no-pager
```
`install.sh` copies the binary, installs the unit and starts the service. it keeps your config, because one already exists. `check-config` should print your node name, three webhooks and the peer.

## 5. quick test on node1
```
alertd send info general "alertd test" "quiet message, no ping"
```
a message should appear in the general channel within a few seconds. test a ping only when you are ready for one:
```
alertd send crit general "alertd ping test" "this one pings everyone"
```

## 6. node2
paste this on node1 to copy the binary and the unit:
```
NODE2=192.168.1.12
scp /usr/local/bin/alertd root@$NODE2:/usr/local/bin/alertd
scp /etc/systemd/system/alertd.service root@$NODE2:/etc/systemd/system/alertd.service
```
then paste this on node2. use the same webhooks and the same token as on node1, and point `PEER_IP` at node1:
```
GENERAL='https://discord.com/api/webhooks/ID/TOKEN'
SECURITY='https://discord.com/api/webhooks/ID/TOKEN'
BACKUP='https://discord.com/api/webhooks/ID/TOKEN'
PEER_IP=192.168.1.11
PEER_NAME=node1
TOKEN='the token printed on node1'

chmod 755 /usr/local/bin/alertd
install -d -m 700 /etc/alertd
(umask 077; cat > /etc/alertd/config.toml <<EOF
token = "$TOKEN"
peer = "http://$PEER_IP:9877"
peer_name = "$PEER_NAME"
check_backups = true

[webhooks]
general = "$GENERAL"
security = "$SECURITY"
backup = "$BACKUP"
EOF
)
chmod 600 /etc/alertd/config.toml
systemctl daemon-reload
systemctl enable --now alertd
alertd check-config
```
check that the nodes see each other. on node1:
```
curl -s -H "X-Alertd-Token: $TOKEN" http://192.168.1.12:9877/health
```
it prints `ok`. without the header it answers 403, which is also correct. if the connection hangs, see the firewall step below.

## 7. send crowdsec bans through alertd
on every node with crowdsec. this replaces the http notification file, a copy of the old one is kept.
```
cp /etc/crowdsec/notifications/http.yaml /root/crowdsec-http.yaml.bak
cat > /etc/crowdsec/notifications/http.yaml <<'EOF'
type: http
name: http_default
log_level: info
format: |-
  {{.|toJson}}
url: http://127.0.0.1:9877/crowdsec
method: POST
headers:
  Content-Type: "application/json"
timeout: 10s
EOF
crowdsec -t && systemctl restart crowdsec
cscli notifications test http_default
```
the profile that lists `http_default` under `notifications` stays as it is. if you have no notification profile yet, add `notifications: [http_default]` to the profiles in `/etc/crowdsec/profiles.yaml`.

## 8. send root mail through alertd
on every node. cron, apt and smartd mail goes to root, this turns it into quiet discord messages.
```
cp /etc/aliases /root/aliases.bak
sed -i '/^root:/d' /etc/aliases
echo 'root: root, "|/usr/local/bin/alertd mail"' >> /etc/aliases
newaliases
printf 'Subject: alertd mail test\n\nhello\n' | sendmail root
```
the local mailbox delivery stays as a fallback. if alertd is down, postfix keeps the mail and retries.

## 9. stop proxmox from emailing you
proxmox sends backup and system mails through its own notification system to the address of `root@pam`, no matter what `.forward` says. paste this once on any node, the setting is cluster wide:
```
GENERAL='https://discord.com/api/webhooks/ID/TOKEN'
BODY='{"embeds":[{"title":"{{ escape title }}","description":"{{ escape message }}","color":{{#if (eq severity "error")}}15548997{{else}}{{#if (eq severity "warning")}}16705372{{else}}9807270{{/if}}{{/if}},"footer":{"text":"Proxmox VE"}}],"allowed_mentions":{"parse":[]}}'
pvesh create /cluster/notifications/endpoints/webhook --name discord-general --url "$GENERAL" --method post --header "name=Content-Type,value=$(printf 'application/json' | base64 -w0)" --body "$(printf '%s' "$BODY" | base64 -w0)"
pvesh create /cluster/notifications/targets/discord-general/test
```
wait for the test message in discord. only then switch the default matcher:
```
pvesh set /cluster/notifications/matchers/default-matcher --target discord-general
```
from now on backup results and proxmox system messages arrive in discord, and no email is sent.

## 10. firewall, only if needed
the nodes must reach each other on tcp 9877. if the proxmox firewall drops by default, allow your lan once for the whole cluster:
```
pvesh create /cluster/firewall/rules --type in --action ACCEPT --proto tcp --dport 9877 --source 192.168.1.0/24 --enable 1 --comment alertd
```
change the source to your own network.

## verify everything
```
systemctl is-active alertd
ps -o rss,cmd -C alertd
journalctl -u alertd -n 20 --no-pager
cat /var/lib/alertd/state.json
```
expect `active`, about 4 MB of rss and no error lines in the journal. after the first poll tick `state.json` lists the guests that were running.

## upgrade
on node1, with the prebuilt release:
```
rm -rf /opt/alertd-src
curl -fsSL https://github.com/T9Tuco/alertd/releases/latest/download/alertd-linux-x86_64.tar.gz | tar xz -C /opt
mv /opt/alertd-linux-x86_64 /opt/alertd-src
install -m 755 /opt/alertd-src/alertd /usr/local/bin/alertd
systemctl restart alertd
scp /usr/local/bin/alertd root@192.168.1.12:/usr/local/bin/alertd.new
ssh root@192.168.1.12 'mv /usr/local/bin/alertd.new /usr/local/bin/alertd && systemctl restart alertd'
```
or from source:
```
cd /opt/alertd-src
git pull
cargo build --release --locked
install -m 755 target/release/alertd /usr/local/bin/alertd
systemctl restart alertd
```
then copy the binary to node2 as above. state and spool survive restarts. while one node restarts, the other may report it as unreachable after three minutes, which is the peer check working.

## uninstall
```
systemctl disable --now alertd
rm -f /usr/local/bin/alertd /etc/systemd/system/alertd.service
systemctl daemon-reload
rm -rf /etc/alertd /var/lib/alertd
cp /root/crowdsec-http.yaml.bak /etc/crowdsec/notifications/http.yaml && systemctl restart crowdsec
cp /root/aliases.bak /etc/aliases && newaliases
```
to give mail back to proxmox, point the default matcher at the builtin target again: `pvesh set /cluster/notifications/matchers/default-matcher --target mail-to-root`.

## day to day
| task | command |
|---|---|
| status | `systemctl status alertd` |
| logs | `journalctl -u alertd -f` |
| memory | `ps -o rss,cmd -C alertd` |
| ping test | `alertd send crit general "test" "ping test"` |
| quiet test | `alertd send info general "test" "quiet"` |
| try without posting | set `dry_run = true` in the config, restart, watch `journalctl -u alertd` |
| inspect state | `cat /var/lib/alertd/state.json` |
| what failed to send | `cat /var/lib/alertd/spool.json` |

## the unit
| setting | why |
|---|---|
| `After=network-online.target pve-cluster.service` | `pvesh` needs the cluster filesystem |
| `Restart=always`, `RestartSec=5` | a crash is a short gap, not an outage |
| `StateDirectory=alertd` | systemd creates `/var/lib/alertd` |
| `NoNewPrivileges`, `ProtectHome`, `PrivateTmp` | cheap hardening that does not get in the way of `pvesh` |
| `MemoryMax=64M`, `Nice=10` | the daemon can never become the problem |

it runs as root because `pvesh`, `smartctl` and reading the whole journal need it.

## troubleshooting
| symptom | look at |
|---|---|
| nothing arrives in discord | `journalctl -u alertd` for `post failed` or `dropped`. test the webhook with curl. look at `spool.json` |
| `alertd mail` fails | is the daemon running. `curl http://127.0.0.1:9877/health` answering 403 proves it listens |
| peer message every few minutes | the token differs between the nodes, port 9877 is blocked, or the other daemon is down |
| a stopped container pings | by design. add its vmid to `ignore_guests` in the config |
| a stopped container never pings | this daemon never saw it running, start it once |
| too many pings | find the alert in the [Alert Reference](Alert-Reference.md) and lower its severity |
| no crowdsec alerts | `cscli notifications test http_default`, then `journalctl -u crowdsec` for plugin errors |
| `smartctl` finds nothing | run `smartctl --scan -j` by hand. usb bridges often need `-d sat`, the scan reports it |
| high memory | it should stay near 4 MB. check the size of `spool.json` |
