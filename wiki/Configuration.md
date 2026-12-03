# Configuration

the daemon reads `/etc/alertd/config.toml`. set `ALERTD_CONFIG` to use another path. keep the file at mode 600, it contains your webhook urls and the shared token. `alertd check-config [path]` parses it and prints a summary without starting anything.

## keys
| key | default | meaning |
|---|---|---|
| `listen` | `0.0.0.0:9877` | address of the local http endpoint |
| `token` | empty | shared secret for `/health`, must be the same on both nodes. with an empty token `/health` answers 403 to everyone |
| `peer` | empty | base url of the other node, for example `http://192.168.1.12:9877`. empty turns the peer check off |
| `peer_name` | `Peer` | name used in the "unreachable" message |
| `state_dir` | `/var/lib/alertd` | where `state.json` and `spool.json` live |
| `wave_threshold` | `5` | bans in one batch window that count as a wave and ping |
| `dedup_secs` | `900` | default cooldown for alerts with a key |
| `check_backups` | `false` | watch vzdump tasks on this node |
| `backup_stale_hours` | `30` | hours without a good backup before an alert |
| `digest_hour` | `8` | local hour after which the daily report is sent |
| `down_grace_secs` | `120` | how long a guest may be down before the alert |
| `ignore_guests` | empty | list of vmids, as strings, that are never watched |
| `priority_scenarios` | `ssh`, `vaultwarden`, `proxmox`, `pve` | crowdsec scenario substrings that ping on a single ban |
| `dry_run` | `false` | print payloads to stdout and never post |
| `webhooks` | empty | table of channel name to webhook url |

`ignore_guests` takes strings: `ignore_guests = ["103", "104"]`.

## webhooks
three channel names are used: `general`, `security`, `backup`. you can point all three at one webhook if you only have one channel. a missing `general` means alerts for unknown channels are dropped, so always set it.

```toml
[webhooks]
general = "https://discord.com/api/webhooks/ID/TOKEN"
security = "https://discord.com/api/webhooks/ID/TOKEN"
backup = "https://discord.com/api/webhooks/ID/TOKEN"
```
a webhook url is a password. whoever has it can post in that channel. if one leaks, delete the webhook in the channel settings and create a new one.

## environment variables
| variable | used by | meaning |
|---|---|---|
| `ALERTD_CONFIG` | daemon | path of the config file |
| `ALERTD_PORT` | `alertd mail`, `alertd send` | port of the local endpoint, default 9877 |

## what is not configurable
the thresholds for disk, ram, storage and temperature, the smart interval, the peer interval and the batch windows are constants in the source. they are easy to find: `poll.rs` for thresholds and intervals, `journal.rs` for batch windows. if you want them in the config, add a field to `Config` with a default and read it where the constant is now.

## a minimal two node setup
node1:
```toml
peer = "http://192.168.1.12:9877"
peer_name = "node2"
token = "the-same-long-random-string"
check_backups = true

[webhooks]
general = "https://discord.com/api/webhooks/ID/TOKEN"
security = "https://discord.com/api/webhooks/ID/TOKEN"
backup = "https://discord.com/api/webhooks/ID/TOKEN"
```
node2 is the same with `peer` pointing at node1.
