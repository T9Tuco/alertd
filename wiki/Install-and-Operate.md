# Install and Operate

## requirements
- a debian 13 machine for the build, the same release as the nodes, so the binary links against the same libc
- a recent rust toolchain
- on the nodes: `pvesh`, `smartctl`, `journalctl`, `systemctl` and `timeout`, all present on a normal proxmox install
- one or three discord webhooks

the proxmox hosts themselves do not need a toolchain. build in a container or on any debian 13 box and copy the binary.

## build
```
cargo test --locked
cargo build --release --locked
```
the release profile is tuned for size: `opt-level = "s"`, `lto`, one codegen unit, `panic = "abort"`, symbols stripped. the result is about 2 MB. `ureq` uses rustls, so there is no openssl dependency.

## install
```
./deploy/install.sh
```
the script copies the binary to `/usr/local/bin/alertd`, creates `/etc/alertd` with mode 700, installs the example config as `config.toml` with mode 600 if none exists yet, installs and starts the systemd unit.

then edit `/etc/alertd/config.toml`, run `alertd check-config`, and `systemctl restart alertd`. repeat on every node.

### the unit
| setting | why |
|---|---|
| `After=network-online.target pve-cluster.service` | `pvesh` needs the cluster filesystem |
| `Restart=always`, `RestartSec=5` | a crash is a short gap, not an outage |
| `StateDirectory=alertd` | systemd creates `/var/lib/alertd` |
| `NoNewPrivileges`, `ProtectHome`, `PrivateTmp` | cheap hardening that does not interfere with `pvesh` |
| `MemoryMax=64M`, `Nice=10` | the daemon can never become the problem |

it runs as root because `pvesh`, `smartctl` and reading the whole journal need it.

## wire up crowdsec
edit `/etc/crowdsec/notifications/http.yaml`:
```yaml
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
```
the profile that lists `http_default` under `notifications` stays as it is. check with `crowdsec -t`, restart crowdsec, then `cscli notifications test http_default`.

## wire up root mail
in `/etc/aliases`:
```
root: root, "|/usr/local/bin/alertd mail"
```
then `newaliases`. the local mailbox delivery stays as a fallback. if alertd is down, the pipe exits with 75 and postfix queues and retries.

## stop proxmox from sending email
proxmox sends backup and system mails through its notification system straight to the address of `root@pam`, which ignores `.forward`. add a webhook endpoint that posts to discord and make it the target of the default matcher:

```
pvesh create /cluster/notifications/endpoints/webhook --name discord-general --url <webhook> --method post --header name=Content-Type,value=<base64 of application/json> --body <base64 of the json body>
pvesh set /cluster/notifications/matchers/default-matcher --target discord-general
```
the body is a handlebars template, for example `{"embeds":[{"title":"{{ escape title }}","description":"{{ escape message }}","footer":{"text":"Proxmox VE"}}],"allowed_mentions":{"parse":[]}}`. test it with `pvesh create /cluster/notifications/targets/discord-general/test` before switching the matcher. this setting is cluster wide.

## firewall
the nodes must reach each other on tcp 9877. if the proxmox firewall drops by default, allow the lan or the other node for that port. nothing else needs to be reachable.

## day to day
| task | command |
|---|---|
| status | `systemctl status alertd` |
| logs | `journalctl -u alertd` |
| memory | `ps -o rss,cmd -C alertd` |
| test a ping path | `alertd send crit general "test" "ping test"` |
| test quietly | `alertd send info general "test" "quiet"` |
| try a config without posting | set `dry_run = true` and watch stdout |
| inspect state | `cat /var/lib/alertd/state.json` |
| what failed to send | `cat /var/lib/alertd/spool.json` |

## upgrade
build the new binary, copy it over `/usr/local/bin/alertd`, `systemctl restart alertd`. state and spool survive. do one node at a time, the other node then covers the gap with its peer check and you may get a short "unreachable" message, which is a nice test.

## troubleshooting
| symptom | look at |
|---|---|
| nothing arrives in discord | `journalctl -u alertd` for `discord ... dropped` or `post failed`. check the webhook with curl. look at `spool.json` |
| `alertd mail` fails | is the daemon running, is `ALERTD_PORT` right, does `curl 127.0.0.1:9877/health` answer 403 (which proves it listens) |
| peer message every few minutes | token differs between the nodes, firewall blocks 9877, or the other daemon is down |
| a stopped container pings | by design, a guest that was running and stopped is a problem. add its vmid to `ignore_guests` |
| a stopped container never pings | it was never seen running by this daemon, start it once |
| too many pings | find the alert in the [Alert Reference](Alert-Reference) and lower its severity |
| no crowdsec alerts | `cscli notifications test http_default`, then check `journalctl -u crowdsec` for plugin errors |
| `smartctl` finds nothing | run `smartctl --scan -j` by hand. usb bridges often need `-d sat`, which the scan reports |
| high rss | it should stay near 4 MB. check `spool.json` size and the number of batches |
